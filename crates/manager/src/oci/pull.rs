use std::{
    fmt::Write as _,
    fs::File,
    io::{self, Seek, Write},
    path::PathBuf,
    time::Duration,
};

use flate2::write::MultiGzDecoder;
use linex_application::{
    BoxFuture,
    secrets::oci::{AdmittedOciPull, OciFailure as Failure, PulledImage, TrustedOciPull},
};
use linex_domain::secrets::{RegistryImage, Sha256Digest};
use reqwest::{Response, header::CONTENT_TYPE};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tar::{Builder, Header};

use super::{
    registry::{Registry, bounded_body, network_error},
    runtime::{DockerAuthorization, DockerRuntime, unlinked_file},
};

const MAX_MANIFEST: usize = 4 * 1024 * 1024;
const MAX_CONFIG: usize = 4 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_LAYERS: usize = 128;
const PULL_TIMEOUT: Duration = Duration::from_mins(5);

const OCI_INDEX: &str = "application/vnd.oci.image.index.v1+json";
const DOCKER_INDEX: &str = "application/vnd.docker.distribution.manifest.list.v2+json";
const OCI_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
const DOCKER_MANIFEST: &str = "application/vnd.docker.distribution.manifest.v2+json";
const MANIFEST_ACCEPT: &str = "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json";

/// Downloads through the pinned registry connector and loads a verified image
/// into a local rootless Docker daemon. No registry I/O is delegated to Docker.
pub struct DockerOciPull {
    runtime: DockerRuntime,
    scratch: PathBuf,
}

impl DockerOciPull {
    /// Scratch is provisioned by the Supervisor on the worker's bounded disk.
    #[must_use]
    pub const fn new(runtime: DockerRuntime, scratch: PathBuf) -> Self {
        Self { runtime, scratch }
    }
}

impl TrustedOciPull for DockerOciPull {
    fn pull(&self, admitted: AdmittedOciPull) -> BoxFuture<'_, Result<PulledImage, Failure>> {
        Box::pin(async move {
            let (image, _version, credential) = admitted.into_parts();
            let mut auth = DockerAuthorization::create(image.target(), &credential)?;
            drop(credential);
            let result = tokio::time::timeout(PULL_TIMEOUT, async {
                let mut registry = Registry::connect(image.target()).await?;
                let archive = unlinked_file(&self.scratch)?;
                download(&mut registry, &mut auth, &image, archive).await
            })
            .await
            .unwrap_or(Err(Failure::Timeout));
            // An unverified cleanup overrides all provider results.
            auth.clear()?;
            drop(auth);
            let (archive, observation, reference) = result?;
            let image_id = observation.image_id.as_str();
            self.runtime
                .load(archive, reference.as_deref().unwrap_or(image_id), image_id)
                .await?;
            Ok(observation)
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    digest: String,
    media_type: String,
    size: u64,
    #[serde(default)]
    urls: Vec<String>,
    data: Option<serde::de::IgnoredAny>,
}

impl Descriptor {
    fn checked_digest(&self) -> Result<Sha256Digest, Failure> {
        if !self.urls.is_empty() || self.data.is_some() {
            return Err(Failure::PolicyDenied);
        }
        Sha256Digest::parse(&self.digest).map_err(|_| Failure::InvalidImage)
    }
}

#[derive(Deserialize)]
struct Platform {
    architecture: String,
    os: String,
    variant: Option<String>,
}

impl Platform {
    fn local(&self) -> bool {
        self.os == "linux"
            && match std::env::consts::ARCH {
                "x86_64" => self.architecture == "amd64" && self.variant.is_none(),
                "aarch64" => {
                    self.architecture == "arm64"
                        && matches!(self.variant.as_deref(), None | Some("v8"))
                }
                _ => false,
            }
    }
}

#[derive(Deserialize)]
struct PlatformManifest {
    #[serde(flatten)]
    descriptor: Descriptor,
    platform: Option<Platform>,
}

#[derive(Deserialize)]
struct ImageIndex {
    manifests: Vec<PlatformManifest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestHeader {
    schema_version: u8,
    media_type: Option<String>,
}

struct ManifestBytes {
    body: zeroize::Zeroizing<Vec<u8>>,
    kind: String,
    digest: Sha256Digest,
}

#[derive(Deserialize)]
struct ImageManifest {
    config: Descriptor,
    layers: Vec<Descriptor>,
}

#[derive(Deserialize)]
struct ImageConfig {
    #[serde(flatten)]
    platform: Platform,
    rootfs: RootFs,
}

#[derive(Deserialize)]
struct RootFs {
    #[serde(rename = "type")]
    kind: String,
    diff_ids: Vec<String>,
}

async fn get_manifest(
    registry: &mut Registry<'_>,
    authorize: impl FnOnce() -> Result<reqwest::header::HeaderValue, Failure>,
    selector: &str,
) -> Result<ManifestBytes, Failure> {
    let url = registry.resource(&format!("manifests/{selector}"))?;
    let response = registry.get(url, MANIFEST_ACCEPT, authorize).await?;
    let kind = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            matches!(
                *value,
                OCI_INDEX | DOCKER_INDEX | OCI_MANIFEST | DOCKER_MANIFEST
            )
        })
        .ok_or(Failure::InvalidImage)?
        .to_owned();
    let advertised_digest = response
        .headers()
        .get("docker-content-digest")
        .map(|value| {
            value
                .to_str()
                .ok()
                .and_then(|value| Sha256Digest::parse(value).ok())
                .ok_or(Failure::InvalidImage)
        })
        .transpose()?;
    let body = bounded_body(response, MAX_MANIFEST).await?;
    let digest = digest(&body)?;
    if advertised_digest.is_some_and(|advertised| advertised != digest)
        || (selector.starts_with("sha256:") && digest.as_str() != selector)
    {
        return Err(Failure::InvalidImage);
    }
    let header: ManifestHeader = decode(&body)?;
    if header.schema_version != 2 || header.media_type.is_some_and(|value| value != kind) {
        return Err(Failure::InvalidImage);
    }
    Ok(ManifestBytes { body, kind, digest })
}

async fn select_manifest(
    registry: &mut Registry<'_>,
    auth: &mut DockerAuthorization,
    image: &RegistryImage,
) -> Result<(Sha256Digest, ManifestBytes), Failure> {
    let hostname = image.target().hostname();
    let manifest = get_manifest(registry, || auth.header(hostname), image.selector()).await?;
    let resolved = manifest.digest.clone();
    if matches!(manifest.kind.as_str(), OCI_MANIFEST | DOCKER_MANIFEST) {
        return Ok((resolved, manifest));
    }
    let index: ImageIndex = decode(&manifest.body)?;
    let mut matching = index.manifests.into_iter().filter(|entry| {
        entry.platform.as_ref().is_some_and(Platform::local)
            && matches!(
                entry.descriptor.media_type.as_str(),
                OCI_MANIFEST | DOCKER_MANIFEST
            )
    });
    let descriptor = matching.next().ok_or(Failure::InvalidImage)?.descriptor;
    if matching.next().is_some() {
        return Err(Failure::InvalidImage);
    }
    let selected = descriptor.checked_digest()?;
    let manifest = get_manifest(registry, || auth.header(hostname), selected.as_str()).await?;
    if manifest.body.len() as u64 != descriptor.size || manifest.kind != descriptor.media_type {
        return Err(Failure::InvalidImage);
    }
    Ok((resolved, manifest))
}

async fn download(
    registry: &mut Registry<'_>,
    auth: &mut DockerAuthorization,
    image: &RegistryImage,
    archive: File,
) -> Result<(File, PulledImage, Option<String>), Failure> {
    let hostname = image.target().hostname();
    let (manifest, selected) = select_manifest(registry, auth, image).await?;
    let selected: ImageManifest = decode(&selected.body)?;
    let image_id = selected.config.checked_digest()?;
    if !matches!(
        selected.config.media_type.as_str(),
        "application/vnd.oci.image.config.v1+json"
            | "application/vnd.docker.container.image.v1+json"
    ) || selected.config.size > MAX_CONFIG as u64
        || selected.layers.len() > MAX_LAYERS
    {
        return Err(Failure::InvalidImage);
    }
    let config_response = blob(registry, auth, hostname, &image_id).await?;
    let config = bounded_body(config_response, MAX_CONFIG).await?;
    if config.len() as u64 != selected.config.size || digest(&config)? != image_id {
        return Err(Failure::InvalidImage);
    }
    let config_meta: ImageConfig = decode(&config)?;
    if !config_meta.platform.local()
        || config_meta.rootfs.kind != "layers"
        || config_meta.rootfs.diff_ids.len() != selected.layers.len()
    {
        return Err(Failure::InvalidImage);
    }

    let mut archive = Builder::new(archive);
    let config_name = "config.json";
    append(&mut archive, config_name, &config)?;
    let mut layer_names = Vec::with_capacity(selected.layers.len());
    let mut budget = ImageBudget {
        compressed: MAX_IMAGE_BYTES,
        expanded: MAX_IMAGE_BYTES,
    };
    for (index, (layer, diff_id)) in selected
        .layers
        .iter()
        .zip(config_meta.rootfs.diff_ids)
        .enumerate()
    {
        let name = format!("layer-{index}.tar");
        let layer_digest = layer.checked_digest()?;
        let diff_id = Sha256Digest::parse(&diff_id).map_err(|_| Failure::InvalidImage)?;
        budget.compressed = budget
            .compressed
            .checked_sub(layer.size)
            .ok_or(Failure::InvalidImage)?;
        let response = blob(registry, auth, hostname, &layer_digest).await?;
        let mut header = header();
        header.set_path(&name).map_err(storage)?;
        header.set_size(layer.size);
        header.set_cksum();
        let entry = archive.get_mut();
        entry.write_all(header.as_bytes()).map_err(storage)?;
        budget.expanded = stream_layer(
            response,
            entry,
            layer,
            &layer_digest,
            &diff_id,
            budget.expanded,
        )
        .await?;
        // The size in the verified descriptor fixes the tar alignment.
        let padding = (512 - layer.size % 512) % 512;
        let padding = usize::try_from(padding).map_err(|_| Failure::InvalidImage)?;
        entry.write_all(&[0_u8; 512][..padding]).map_err(storage)?;
        layer_names.push(name);
    }

    let tag = (!image.by_digest()).then(|| {
        format!(
            "{hostname}/{}:{}",
            image.target().repository(),
            image.selector()
        )
    });
    let docker_manifest = serde_json::json!([{
        "Config": config_name,
        "Layers": layer_names,
        "RepoTags": tag.as_ref().into_iter().collect::<Vec<_>>(),
    }]);
    let docker_manifest = serde_json::to_vec(&docker_manifest).map_err(|_| Failure::Unavailable)?;
    append(&mut archive, "manifest.json", &docker_manifest)?;
    let mut archive = archive.into_inner().map_err(storage)?;
    archive.rewind().map_err(storage)?;
    Ok((archive, PulledImage { manifest, image_id }, tag))
}

async fn blob(
    registry: &mut Registry<'_>,
    auth: &mut DockerAuthorization,
    hostname: &str,
    digest: &Sha256Digest,
) -> Result<Response, Failure> {
    let url = registry.resource(&format!("blobs/{}", digest.as_str()))?;
    registry
        .get(url, "application/octet-stream", || auth.header(hostname))
        .await
}

struct ImageBudget {
    compressed: u64,
    expanded: u64,
}

struct ExpandedLayer {
    sha: Sha256,
    remaining: u64,
}

impl Write for ExpandedLayer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(data.len() as u64)
            .ok_or(io::ErrorKind::FileTooLarge)?;
        self.sha.update(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

enum LayerContent {
    Tar(ExpandedLayer),
    Gzip(Box<MultiGzDecoder<ExpandedLayer>>),
}

impl LayerContent {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        match self {
            Self::Tar(writer) => writer.write_all(bytes),
            Self::Gzip(writer) => writer.write_all(bytes),
        }
        .map_err(|_| Failure::InvalidImage)
    }

    fn finish(self) -> Result<ExpandedLayer, Failure> {
        match self {
            Self::Tar(writer) => Ok(writer),
            Self::Gzip(writer) => writer.finish().map_err(|_| Failure::InvalidImage),
        }
    }
}

async fn stream_layer(
    mut response: Response,
    archive: &mut (impl Write + Send),
    layer: &Descriptor,
    expected: &Sha256Digest,
    diff_id: &Sha256Digest,
    budget: u64,
) -> Result<u64, Failure> {
    let expanded = ExpandedLayer {
        sha: Sha256::new(),
        remaining: budget,
    };
    let mut expanded = match layer.media_type.as_str() {
        "application/vnd.oci.image.layer.v1.tar" => LayerContent::Tar(expanded),
        "application/vnd.oci.image.layer.v1.tar+gzip"
        | "application/vnd.docker.image.rootfs.diff.tar.gzip" => {
            LayerContent::Gzip(Box::new(MultiGzDecoder::new(expanded)))
        }
        _ => return Err(Failure::PolicyDenied),
    };
    let mut remaining = layer.size;
    let mut sha = Sha256::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error(&error))?
    {
        remaining = remaining
            .checked_sub(chunk.len() as u64)
            .ok_or(Failure::InvalidImage)?;
        sha.update(&chunk);
        expanded.write(&chunk)?;
        archive.write_all(&chunk).map_err(storage)?;
    }
    let expanded = expanded.finish()?;
    if remaining != 0
        || &finish_digest(sha)? != expected
        || &finish_digest(expanded.sha)? != diff_id
    {
        return Err(Failure::InvalidImage);
    }
    Ok(expanded.remaining)
}

fn header() -> Header {
    let mut header = Header::new_gnu();
    header.set_mode(0o600);
    header.set_entry_type(tar::EntryType::Regular);
    header
}

fn append(archive: &mut Builder<File>, name: &str, body: &[u8]) -> Result<(), Failure> {
    let mut header = header();
    header.set_size(body.len() as u64);
    archive
        .append_data(&mut header, name, body)
        .map_err(storage)
}

fn decode<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(data).map_err(|_| Failure::InvalidImage)
}

fn digest(bytes: &[u8]) -> Result<Sha256Digest, Failure> {
    let mut hash = Sha256::new();
    hash.update(bytes);
    finish_digest(hash)
}

fn finish_digest(hash: Sha256) -> Result<Sha256Digest, Failure> {
    let mut digest = String::with_capacity(71);
    digest.push_str("sha256:");
    for byte in hash.finalize() {
        write!(&mut digest, "{byte:02x}").map_err(|_| Failure::InvalidImage)?;
    }
    Sha256Digest::parse(&digest).map_err(|_| Failure::InvalidImage)
}

fn storage(_: io::Error) -> Failure {
    Failure::Unavailable
}
