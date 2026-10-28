use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use linex_application::ProtocolSecret;
use ring::{
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};
use zeroize::Zeroizing;

use super::{FailureKind, Operation, ProviderFailure, failure};

pub(super) struct AppSigner {
    key: RsaKeyPair,
    app_id: u64,
}

impl AppSigner {
    pub(super) fn new(app_id: u64, pem: &ProtocolSecret) -> Result<Self, ProviderFailure> {
        let invalid = || failure(Operation::GitInstallationRead, FailureKind::InvalidInput);
        if app_id == 0 || app_id > i64::MAX.cast_unsigned() || pem.expose().len() > 65_536 {
            return Err(invalid());
        }
        let pem = pem.expose_text().map_err(|_| invalid())?.trim();
        let (body, pkcs8) = [("PRIVATE KEY", true), ("RSA PRIVATE KEY", false)]
            .into_iter()
            .find_map(|(label, pkcs8)| {
                pem.strip_prefix(&format!("-----BEGIN {label}-----"))
                    .and_then(|body| body.strip_suffix(&format!("-----END {label}-----")))
                    .map(|body| (body, pkcs8))
            })
            .ok_or_else(invalid)?;
        let encoded = Zeroizing::new(
            body.chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect::<String>(),
        );
        let der = Zeroizing::new(STANDARD.decode(encoded.as_bytes()).map_err(|_| invalid())?);
        let key = if pkcs8 {
            RsaKeyPair::from_pkcs8(&der)
        } else {
            RsaKeyPair::from_der(&der)
        }
        .map_err(|_| invalid())?;
        Ok(Self { key, app_id })
    }

    pub(super) fn jwt(&self, now: i64) -> Result<Zeroizing<String>, ProviderFailure> {
        let invalid = || failure(Operation::GitInstallationRead, FailureKind::Permanent);
        if now < 60 {
            return Err(invalid());
        }
        let claims = format!(
            "{{\"iat\":{},\"exp\":{},\"iss\":\"{}\"}}",
            now - 60,
            now + 540,
            self.app_id
        );
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let unsigned = Zeroizing::new(format!(
            "{header}.{}",
            URL_SAFE_NO_PAD.encode(claims.as_bytes())
        ));
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                unsigned.as_bytes(),
                &mut signature,
            )
            .map_err(|_| invalid())?;
        Ok(Zeroizing::new(format!(
            "{}.{}",
            unsigned.as_str(),
            URL_SAFE_NO_PAD.encode(signature)
        )))
    }
}
