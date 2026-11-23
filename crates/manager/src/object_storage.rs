//! Private S3 adapter for Plane raw objects. No arbitrary URLs or bucket writes.
use std::{fmt::Write as _, time::Duration};

use linex_application::{
    BoxFuture, TenantContext,
    ports::providers::{
        EffectCertainty, EffectDeduplication, EffectReceipt, ExternalId, FailureKind,
        MAX_OBJECT_BYTES, ObjectBytes, ObjectKey, ObjectMetadata, ObjectReceipt, ObjectStore,
        Observation, Operation, ProviderFailure, ProviderKind, ProviderMetadata, ProviderResult,
        PutObject, RateObservation, ResourceScope, StoredObject,
    },
};
use linex_domain::{Actor, ProviderEffectId, SystemActor};
use reqwest::{Client, Method, Response, StatusCode, header::HeaderValue};
use ring::hmac;
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description};
use url::Url;
use zeroize::Zeroizing;

use crate::config::S3Config;

pub struct S3WebhookStore {
    client: Client,
    base: Url,
    region: String,
    access_key: Zeroizing<String>,
    secret_key: Zeroizing<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct InvalidObjectStorage;

fn hex(bytes: &[u8]) -> String {
    let mut value = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut value, "{byte:02x}").expect("String writes cannot fail");
    }
    value
}

fn segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

impl S3WebhookStore {
    /// # Errors
    /// Rejects unsupported addressing or malformed authentication settings.
    pub fn new(config: &S3Config) -> Result<Self, InvalidObjectStorage> {
        let mut base = config.endpoint.clone();
        let access_key = Zeroizing::new(config.access_key_id.expose_secret(str::to_owned));
        let secret_key = Zeroizing::new(config.secret_access_key.expose_secret(str::to_owned));
        if !segment(&config.bucket)
            || !segment(&config.region)
            || !segment(&access_key)
            || !base
                .path()
                .split('/')
                .filter(|s| !s.is_empty())
                .all(segment)
        {
            return Err(InvalidObjectStorage);
        }
        if config.path_style {
            let path = format!("{}/{}/", base.path().trim_end_matches('/'), config.bucket);
            base.set_path(&path);
        } else {
            let host = base.domain().ok_or(InvalidObjectStorage)?;
            let host = format!("{}.{host}", config.bucket);
            base.set_host(Some(&host))
                .map_err(|_| InvalidObjectStorage)?;
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| InvalidObjectStorage)?;
        Ok(Self {
            client,
            base,
            region: config.region.clone(),
            access_key,
            secret_key,
        })
    }

    async fn request(
        &self,
        method: Method,
        key: ObjectKey,
        body: &[u8],
        operation: Operation,
    ) -> Result<Response, ProviderFailure> {
        let mut url = self.base.clone();
        let name = hex(&key.0);
        let path = format!("{}/plane-webhooks/{name}", url.path().trim_end_matches('/'));
        url.set_path(&path);
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let payload_hash = hex(&Sha256::digest(body));
        let now = OffsetDateTime::now_utc();
        let dates =
            format_description::parse_borrowed::<2>("[year][month][day]T[hour][minute][second]Z")
                .map_err(|_| rejected(operation, FailureKind::Permanent))?;
        let date_time = now
            .format(&dates)
            .map_err(|_| rejected(operation, FailureKind::Permanent))?;
        let date = &date_time[..8];
        let signed = sign(SignatureInput {
            method: &method,
            path: &path,
            host,
            payload_hash: &payload_hash,
            date_time: &date_time,
            date,
            region: &self.region,
            secret_key: &self.secret_key,
        });
        let mut authorization = HeaderValue::from_str(&format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key.as_str(),
            signed.scope,
            signed.headers,
            signed.tag,
        ))
        .map_err(|_| rejected(operation, FailureKind::Permanent))?;
        authorization.set_sensitive(true);
        let mut request = self
            .client
            .request(method.clone(), url)
            .header("authorization", authorization)
            .header("x-amz-content-sha256", payload_hash)
            .header("x-amz-date", date_time);
        if method == Method::PUT {
            request = request.header("if-none-match", "*").body(body.to_vec());
        }
        request.send().await.map_err(|_| {
            failure(
                operation,
                FailureKind::Transient,
                if matches!(operation, Operation::ObjectPut | Operation::ObjectDelete) {
                    EffectCertainty::Unknown
                } else {
                    EffectCertainty::Rejected
                },
            )
        })
    }

    async fn read_object(
        &self,
        key: ObjectKey,
        op: Operation,
    ) -> Result<StoredObject, ProviderFailure> {
        let mut response = self.request(Method::GET, key, &[], op).await?;
        if response.status() != StatusCode::OK {
            return Err(http_failure(op, response.status()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| rejected(op, FailureKind::Transient))?
        {
            if bytes.len() + chunk.len() > MAX_OBJECT_BYTES {
                return Err(rejected(op, FailureKind::InvalidData));
            }
            bytes.extend_from_slice(&chunk);
        }
        let metadata = metadata(&bytes);
        let bytes = ObjectBytes::new(bytes).map_err(|_| rejected(op, FailureKind::InvalidData))?;
        Ok(StoredObject { metadata, bytes })
    }
}

#[derive(Clone, Copy)]
struct SignatureInput<'a> {
    method: &'a Method,
    path: &'a str,
    host: &'a str,
    payload_hash: &'a str,
    date_time: &'a str,
    date: &'a str,
    region: &'a str,
    secret_key: &'a str,
}

struct Signed {
    headers: &'static str,
    scope: String,
    tag: String,
}

fn sign(input: SignatureInput<'_>) -> Signed {
    let SignatureInput {
        method,
        path,
        host,
        payload_hash,
        date_time,
        date,
        region,
        secret_key,
    } = input;
    let condition = if *method == Method::PUT {
        "if-none-match:*\n"
    } else {
        ""
    };
    let headers = if *method == Method::PUT {
        "host;if-none-match;x-amz-content-sha256;x-amz-date"
    } else {
        "host;x-amz-content-sha256;x-amz-date"
    };
    let canonical = format!(
        "{method}\n{path}\n\nhost:{host}\n{condition}x-amz-content-sha256:{payload_hash}\nx-amz-date:{date_time}\n\n{headers}\n{payload_hash}"
    );
    let scope = format!("{date}/{region}/s3/aws4_request");
    let message = format!(
        "AWS4-HMAC-SHA256\n{date_time}\n{scope}\n{}",
        hex(&Sha256::digest(canonical))
    );
    let seed = Zeroizing::new(format!("AWS4{secret_key}"));
    let sign_with = |key: &[u8], value: &str| {
        hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), value.as_bytes())
    };
    let date_key = sign_with(seed.as_bytes(), date);
    let region_key = sign_with(date_key.as_ref(), region);
    let service_key = sign_with(region_key.as_ref(), "s3");
    let signing_key = sign_with(service_key.as_ref(), "aws4_request");
    let tag = hex(sign_with(signing_key.as_ref(), &message).as_ref());
    Signed {
        headers,
        scope,
        tag,
    }
}

fn authorize(
    context: TenantContext,
    scope: &ResourceScope,
    op: Operation,
) -> Result<(), ProviderFailure> {
    if context.actor() != Actor::System(SystemActor::Manager)
        || context.organization_id() != scope.organization_id
    {
        return Err(rejected(op, FailureKind::Denied));
    }
    Ok(())
}

fn diagnostics(operation: Operation) -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Object,
        operation,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate: RateObservation::default(),
    }
}

fn failure(op: Operation, kind: FailureKind, certainty: EffectCertainty) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty,
        metadata: Box::new(diagnostics(op)),
    }
}

fn rejected(op: Operation, kind: FailureKind) -> ProviderFailure {
    failure(op, kind, EffectCertainty::Rejected)
}

fn http_failure(op: Operation, status: StatusCode) -> ProviderFailure {
    let kind = match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => FailureKind::Denied,
        StatusCode::NOT_FOUND => FailureKind::Missing,
        StatusCode::TOO_MANY_REQUESTS => FailureKind::Throttled,
        StatusCode::CONFLICT => FailureKind::Transient,
        status if status.is_server_error() => FailureKind::Transient,
        _ => FailureKind::Permanent,
    };
    let uncertain =
        status.is_server_error() && matches!(op, Operation::ObjectPut | Operation::ObjectDelete);
    failure(
        op,
        kind,
        if uncertain {
            EffectCertainty::Unknown
        } else {
            EffectCertainty::Rejected
        },
    )
}

fn metadata(bytes: &[u8]) -> ObjectMetadata {
    ObjectMetadata {
        size: bytes.len() as u64,
        sha256: Sha256::digest(bytes).into(),
    }
}

fn effect(
    id: ProviderEffectId,
    key: ObjectKey,
    deduplication: EffectDeduplication,
    op: Operation,
) -> Result<EffectReceipt, ProviderFailure> {
    let provider_id =
        ExternalId::new(hex(&key.0)).map_err(|_| rejected(op, FailureKind::InvalidData))?;
    Ok(EffectReceipt {
        effect_id: id,
        provider_id,
        deduplication,
    })
}

impl ObjectStore for S3WebhookStore {
    fn put(
        &self,
        context: TenantContext,
        object: PutObject,
    ) -> BoxFuture<'_, ProviderResult<ObjectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectPut;
            authorize(context, &object.scope, op)?;
            let bytes = object.bytes.as_bytes();
            let expected = metadata(bytes);
            let result = self.request(Method::PUT, object.key, bytes, op).await;
            let deduplication = match result {
                Ok(response) if response.status() == StatusCode::OK => EffectDeduplication::Native,
                Ok(response) if response.status() == StatusCode::PRECONDITION_FAILED => {
                    let observed = self.read_object(object.key, Operation::ObjectRead).await?;
                    if observed.metadata != expected {
                        return Err(rejected(op, FailureKind::Conflict));
                    }
                    EffectDeduplication::Reconciled
                }
                Ok(response) => return Err(http_failure(op, response.status())),
                Err(error) if error.certainty == EffectCertainty::Unknown => {
                    let observed = self
                        .read_object(object.key, Operation::ObjectRead)
                        .await
                        .map_err(|_| error)?;
                    if observed.metadata != expected {
                        return Err(rejected(op, FailureKind::Conflict));
                    }
                    EffectDeduplication::Reconciled
                }
                Err(error) => return Err(error),
            };
            Ok(Observation {
                value: ObjectReceipt {
                    effect: effect(object.effect_id, object.key, deduplication, op)?,
                    metadata: expected,
                },
                metadata: diagnostics(op),
            })
        })
    }

    fn metadata<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<ObjectMetadata>> {
        Box::pin(async move {
            let op = Operation::ObjectMetadata;
            authorize(context, scope, op)?;
            let value = self.read_object(key, op).await?.metadata;
            Ok(Observation {
                value,
                metadata: diagnostics(op),
            })
        })
    }

    fn read<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<StoredObject>> {
        Box::pin(async move {
            let op = Operation::ObjectRead;
            authorize(context, scope, op)?;
            let value = self.read_object(key, op).await?;
            Ok(Observation {
                value,
                metadata: diagnostics(op),
            })
        })
    }

    fn delete<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
        id: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectDelete;
            authorize(context, scope, op)?;
            let response = self.request(Method::DELETE, key, &[], op).await?;
            if !matches!(
                response.status(),
                StatusCode::NO_CONTENT | StatusCode::NOT_FOUND
            ) {
                return Err(http_failure(op, response.status()));
            }
            let value = effect(id, key, EffectDeduplication::Native, op)?;
            Ok(Observation {
                value,
                metadata: diagnostics(op),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, body::Bytes, extract::Request, routing::put};

    #[tokio::test]
    async fn s3_conditional_put_signs_exact_bytes_and_uses_an_opaque_path() {
        const BODY: &[u8] = b"{ \"synthetic\": true }\n";
        let key = ObjectKey([0xff; 32]);
        let path = format!("/private-bucket/plane-webhooks/{}", "ff".repeat(32));
        let (sent, received) = tokio::sync::oneshot::channel();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Some(sent)));
        let app = Router::new().route(
            &path,
            put(move |request: Request| async move {
                let (parts, body) = request.into_parts();
                let bytes: Bytes = axum::body::to_bytes(body, 1_024).await.unwrap();
                let sender = sent.lock().unwrap().take().unwrap();
                sender.send((parts.headers, bytes)).unwrap();
                axum::http::StatusCode::OK
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!(
            "http://{}/private-bucket/",
            server.local_addr().unwrap()
        ))
        .unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(server, app).await.unwrap();
        });
        let storage = S3WebhookStore {
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()
                .unwrap(),
            base,
            region: "test-region".into(),
            access_key: Zeroizing::new("synthetic-access".into()),
            secret_key: Zeroizing::new("synthetic-signing-secret".into()),
        };
        let response = storage
            .request(Method::PUT, key, BODY, Operation::ObjectPut)
            .await
            .unwrap();
        handle.abort();
        assert_eq!(response.status(), StatusCode::OK);
        let (headers, bytes) = received.await.unwrap();
        assert_eq!(&bytes[..], BODY);
        assert_eq!(headers["if-none-match"], "*");
        assert_eq!(headers["x-amz-content-sha256"], hex(&Sha256::digest(BODY)));
        let authorization = headers["authorization"].to_str().unwrap();
        assert!(
            authorization
                .contains("SignedHeaders=host;if-none-match;x-amz-content-sha256;x-amz-date")
        );
        assert!(authorization.contains("/test-region/s3/aws4_request"));
        assert!(!authorization.contains("synthetic-signing-secret"));
    }
}
