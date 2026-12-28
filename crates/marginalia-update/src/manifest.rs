use std::collections::BTreeMap;

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;

use crate::{Error, Source, target};

pub const MANIFEST: &str = "marginalia-update.json";
const MAX_MANIFEST: u64 = 256 * 1024;
const MAX_ASSET: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// The signed description of one release.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub schema: u32,
    pub version: Version,
    #[serde(default)]
    pub notes: String,
    pub assets: BTreeMap<String, Asset>,
}

impl Release {
    /// The release in `manifest`, if `signature` by `key` covers exactly these bytes.
    pub fn verify(manifest: &[u8], signature: &str, key: &str) -> Result<Self, Error> {
        let bad = |error: minisign_verify::Error| Error::Signature(error.to_string());
        let key = PublicKey::from_base64(key).map_err(bad)?;
        let signature = Signature::decode(signature).map_err(bad)?;
        key.verify(manifest, &signature, false).map_err(bad)?;
        let release: Self = serde_json::from_slice(manifest).map_err(|error| Error::Manifest(error.to_string()))?;
        if release.schema != 1 {
            return Err(Error::Manifest(format!("unknown schema {}", release.schema)));
        }
        for asset in release.assets.values() {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
            if asset.name.is_empty() || asset.name.starts_with('.') || !asset.name.chars().all(plain) {
                return Err(Error::Manifest(format!("bad file name {:?}", asset.name)));
            }
            if asset.sha256.len() != 64 || asset.size == 0 || asset.size > MAX_ASSET {
                return Err(Error::Manifest(format!("bad size or checksum of {}", asset.name)));
            }
        }
        Ok(release)
    }

    /// This platform's archive.
    pub fn asset(&self) -> Option<&Asset> {
        self.assets.get(&target())
    }
}

impl Source {
    /// The newest release when it is newer than `current`; `None` when there is nothing newer, or no release yet.
    pub async fn check(&self, current: &Version) -> Result<Option<Release>, Error> {
        let Some(manifest) = self.small(MANIFEST).await? else {
            return Ok(None);
        };
        let signature = self
            .small(&format!("{MANIFEST}.minisig"))
            .await?
            .ok_or_else(|| Error::Signature("the release has no signature".into()))?;
        let signature = String::from_utf8(signature).map_err(|error| Error::Signature(error.to_string()))?;
        let release = Release::verify(&manifest, &signature, &self.key)?;
        // An old, validly signed manifest served again must not downgrade the app.
        Ok((release.version > *current && release.version.pre.is_empty()).then_some(release))
    }

    async fn small(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let mut response = self.http.get(self.latest(name)).send().await?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            status => return Err(Error::Status(status)),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() as u64 > MAX_MANIFEST {
                return Err(Error::Manifest(format!("{name} is too large")));
            }
        }
        Ok(Some(body))
    }
}
