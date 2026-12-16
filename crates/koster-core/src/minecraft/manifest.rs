use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::error::{KosterError, Result};
use crate::fs_util::write_json_atomic;
use crate::minecraft::rules::Rule;
use crate::net::{ExpectedHash, HttpClient};
use crate::paths::KosterPaths;

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// Root Mojang version manifest (`version_manifest_v2.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub release_time: Option<String>,
}

/// Complete Mojang `<version>.json` supporting both modern (`arguments`) and legacy (`minecraftArguments`) formats.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDetails {
    pub id: String,
    #[serde(rename = "type", default)]
    pub version_type: String,
    pub main_class: String,
    #[serde(default)]
    pub inherits_from: Option<String>,
    #[serde(default)]
    pub arguments: Option<VersionArguments>,
    #[serde(default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default)]
    pub downloads: Option<VersionDownloads>,
    #[serde(default)]
    pub java_version: Option<JavaVersionRef>,
    #[serde(default)]
    pub libraries: Vec<LibraryEntry>,
}

impl VersionDetails {
    /// Returns the recommended Java major version (defaulting to `8` for legacy manifests without `javaVersion`).
    pub fn required_java_major(&self) -> u32 {
        self.java_version
            .as_ref()
            .map(|jv| jv.major_version)
            .unwrap_or(8)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionArguments {
    #[serde(default)]
    pub game: Vec<ArgumentEntry>,
    #[serde(default)]
    pub jvm: Vec<ArgumentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentEntry {
    Simple(String),
    Conditional {
        #[serde(default)]
        rules: Vec<Rule>,
        value: StringOrVec,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StringOrVec {
    Single(String),
    Multiple(Vec<String>),
}

impl StringOrVec {
    pub fn as_slice_vec(&self) -> Vec<&str> {
        match self {
            Self::Single(s) => vec![s.as_str()],
            Self::Multiple(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub total_size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionDownloads {
    #[serde(default)]
    pub client: Option<DownloadArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadArtifact {
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersionRef {
    #[serde(default)]
    pub component: String,
    pub major_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    #[serde(default)]
    pub natives: Option<HashMap<String, String>>,
    #[serde(default)]
    pub extract: Option<ExtractRules>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryDownloads {
    #[serde(default)]
    pub artifact: Option<LibraryArtifact>,
    #[serde(default)]
    pub classifiers: HashMap<String, LibraryArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryArtifact {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractRules {
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Fetches Mojang's `version_manifest_v2.json`, caching it on disk and falling back to cache offline.
pub async fn fetch_version_manifest(
    http: &HttpClient,
    paths: &KosterPaths,
) -> Result<VersionManifest> {
    let cache_path = paths.cache_dir().join("version_manifest_v2.json");

    match http.get_json::<VersionManifest>(VERSION_MANIFEST_URL).await {
        Ok(manifest) => {
            let manifest_clone = manifest.clone();
            let cache_clone = cache_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(err) = write_json_atomic(&cache_clone, &manifest_clone) {
                    warn!(error = %err, "Failed to cache version_manifest_v2.json");
                }
            })
            .await;
            Ok(manifest)
        }
        Err(err) => match tokio::fs::read(&cache_path).await {
            Ok(bytes) => {
                warn!(
                    error = %err,
                    cache = %cache_path.display(),
                    "Failed to fetch version_manifest_v2.json; using cached manifest"
                );
                let cached: VersionManifest = serde_json::from_slice(&bytes)?;
                Ok(cached)
            }
            Err(_) => Err(err),
        },
    }
}

/// Downloads (with SHA-1 verification) and loads `<versions_dir>/<id>/<id>.json`.
pub async fn fetch_version_details(
    http: &HttpClient,
    paths: &KosterPaths,
    version_id: &str,
) -> Result<VersionDetails> {
    let trimmed = version_id.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(KosterError::InvalidName(format!(
            "Invalid Minecraft version identifier: '{version_id}'"
        )));
    }

    let version_json_path = paths
        .versions_dir()
        .join(trimmed)
        .join(format!("{trimmed}.json"));

    match fetch_version_manifest(http, paths).await {
        Ok(manifest) => {
            if let Some(entry) = manifest.versions.iter().find(|v| v.id == trimmed) {
                let expected = entry.sha1.as_deref().map(ExpectedHash::sha1);
                if let Err(err) = http
                    .download_file(&entry.url, &version_json_path, expected.as_ref(), None)
                    .await
                {
                    if tokio::fs::try_exists(&version_json_path)
                        .await
                        .unwrap_or(false)
                    {
                        warn!(
                            version = trimmed,
                            error = %err,
                            "Failed to download version JSON; falling back to cached file"
                        );
                    } else {
                        return Err(err);
                    }
                }
            } else if !tokio::fs::try_exists(&version_json_path)
                .await
                .unwrap_or(false)
            {
                return Err(KosterError::LaunchError(format!(
                    "Minecraft version '{trimmed}' was not found in Mojang manifest"
                )));
            }
        }
        Err(err) => {
            if !tokio::fs::try_exists(&version_json_path)
                .await
                .unwrap_or(false)
            {
                return Err(err);
            }
            warn!(
                version = trimmed,
                error = %err,
                "Offline mode: using cached version JSON"
            );
        }
    }

    let bytes = tokio::fs::read(&version_json_path).await?;
    let details: VersionDetails = serde_json::from_slice(&bytes)?;
    Ok(details)
}

/// Downloads (with SHA-1 verification) and loads `<assets_dir>/indexes/<id>.json`.
pub async fn fetch_asset_index(
    http: &HttpClient,
    paths: &KosterPaths,
    index_ref: &AssetIndexRef,
) -> Result<AssetIndex> {
    let index_path = paths
        .assets_dir()
        .join("indexes")
        .join(format!("{}.json", index_ref.id));
    let expected = ExpectedHash::sha1(&index_ref.sha1);

    if let Err(err) = http
        .download_file(&index_ref.url, &index_path, Some(&expected), None)
        .await
    {
        if tokio::fs::try_exists(&index_path).await.unwrap_or(false) {
            warn!(
                index = %index_ref.id,
                error = %err,
                "Failed to refresh asset index; using cached copy"
            );
        } else {
            return Err(err);
        }
    }

    let bytes = tokio::fs::read(&index_path).await?;
    let index: AssetIndex = serde_json::from_slice(&bytes)?;
    Ok(index)
}
