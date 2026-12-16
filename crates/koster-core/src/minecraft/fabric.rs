use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::error::{KosterError, Result};
use crate::fs_util::write_json_atomic;
use crate::minecraft::manifest::{LibraryEntry, VersionArguments, VersionDetails};
use crate::minecraft::rules::{LaunchFeatures, Platform, evaluate_rules};
use crate::net::HttpClient;
use crate::paths::KosterPaths;

pub const FABRIC_META_BASE_URL: &str = "https://meta.fabricmc.net";
pub const DEFAULT_LIBRARIES_BASE_URL: &str = "https://libraries.minecraft.net";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricLoaderEntry {
    pub loader: FabricLoaderInfo,
    #[serde(default)]
    pub intermediary: Option<FabricIntermediaryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricLoaderInfo {
    pub version: String,
    #[serde(default)]
    pub stable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricIntermediaryInfo {
    pub version: String,
    #[serde(default)]
    pub stable: bool,
}

/// Shared version overlay profile used by Fabric, Forge, and NeoForge.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoaderProfileOverlay {
    pub id: String,
    #[serde(default)]
    pub inherits_from: Option<String>,
    pub main_class: String,
    #[serde(default)]
    pub arguments: Option<VersionArguments>,
    #[serde(default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub libraries: Vec<LibraryEntry>,
}

/// Backwards-compatible alias for Fabric profiles.
pub type FabricProfile = LoaderProfileOverlay;

/// Parsed Maven artifact coordinates (`group:artifact:version[:classifier][@ext]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MavenCoordinate {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub extension: String,
}

/// Deduplication key for libraries on the JVM classpath: `(group, artifact, classifier)`.
pub type LibraryKey = (String, String, Option<String>);

impl MavenCoordinate {
    /// Parses a Maven coordinate string like `org.ow2.asm:asm:9.10.1` or
    /// `org.lwjgl:lwjgl:3.3.3:natives-linux` or `net.neoforged:neoform:1.21.4@zip`.
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let (coords, extension) = match trimmed.split_once('@') {
            Some((c, ext)) if !ext.is_empty() => (c, ext.to_string()),
            _ => (trimmed, "jar".to_string()),
        };

        let parts: Vec<&str> = coords.split(':').collect();
        if parts.len() < 3 || parts.len() > 4 {
            return Err(KosterError::InvalidName(format!(
                "Invalid Maven coordinate: '{raw}'"
            )));
        }

        let group = parts[0].trim();
        let artifact = parts[1].trim();
        let version = parts[2].trim();
        let classifier = parts
            .get(3)
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .map(str::to_string);

        if group.is_empty() || artifact.is_empty() || version.is_empty() {
            return Err(KosterError::InvalidName(format!(
                "Incomplete Maven coordinate: '{raw}'"
            )));
        }

        Ok(Self {
            group: group.to_string(),
            artifact: artifact.to_string(),
            version: version.to_string(),
            classifier,
            extension,
        })
    }

    /// Relative Maven repository path using `/` separators.
    pub fn relative_path(&self) -> String {
        let group_path = self.group.replace('.', "/");
        match &self.classifier {
            Some(cls) => format!(
                "{group_path}/{}/{}/{}-{}-{cls}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
            None => format!(
                "{group_path}/{}/{}/{}-{}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
        }
    }

    /// Builds a download URL from an optional Maven repository base URL.
    pub fn download_url(&self, base_url: Option<&str>) -> String {
        let base = base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_LIBRARIES_BASE_URL)
            .trim_end_matches('/');
        format!("{base}/{}", self.relative_path())
    }

    /// Deduplication key `(group, artifact, classifier)` ignoring version.
    pub fn dedup_key(&self) -> LibraryKey {
        (
            self.group.clone(),
            self.artifact.clone(),
            self.classifier.clone(),
        )
    }
}

/// A resolved library artifact (classpath JAR or legacy native JAR).
///
/// `url == None` indicates a locally-generated or installer-extracted library (e.g. Forge/NeoForge
/// patched jars) that must remain on the classpath without attempting a remote download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLibrary {
    pub name: String,
    pub key: LibraryKey,
    pub relative_path: String,
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub is_native: bool,
    pub extract_exclude: Vec<String>,
}

/// Fetches available Fabric loader versions for a given Minecraft version.
pub async fn fetch_fabric_loaders(
    http: &HttpClient,
    mc_version: &str,
) -> Result<Vec<FabricLoaderEntry>> {
    let url = format!(
        "{FABRIC_META_BASE_URL}/v2/versions/loader/{}",
        mc_version.trim()
    );
    http.get_json(&url).await
}

/// Resolves an explicit or auto-selected (latest stable) Fabric loader version.
pub async fn resolve_fabric_loader_version(
    http: &HttpClient,
    mc_version: &str,
    requested_version: &str,
) -> Result<String> {
    let trimmed = requested_version.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }

    let entries = fetch_fabric_loaders(http, mc_version).await?;
    let picked = entries
        .iter()
        .find(|e| e.loader.stable)
        .or_else(|| entries.first())
        .ok_or_else(|| {
            KosterError::LaunchError(format!(
                "No Fabric loader versions available for Minecraft '{mc_version}'"
            ))
        })?;

    Ok(picked.loader.version.clone())
}

/// Scans `<versions_dir>/fabric-loader-*-{mc_version}/profile.json` and returns the latest cached match.
pub fn find_cached_fabric_profile(paths: &KosterPaths, mc_version: &str) -> Option<PathBuf> {
    let suffix = format!("-{}", mc_version.trim());
    let entries = fs::read_dir(paths.versions_dir()).ok()?;

    let mut matches: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let dir_path = entry.path();
        if !dir_path.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix("fabric-loader-")
            && let Some(loader_ver) = rest.strip_suffix(&suffix)
            && !loader_ver.is_empty()
        {
            let profile_path = dir_path.join("profile.json");
            if profile_path.is_file() {
                matches.push((loader_ver.to_string(), profile_path));
            }
        }
    }

    matches.sort_by(|a, b| compare_dotted_versions(&a.0, &b.0));
    matches.pop().map(|(_, p)| p)
}

fn compare_dotted_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> {
        s.split(['.', '-', '_'])
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    parse(a).cmp(&parse(b)).then_with(|| a.cmp(b))
}

/// Fetches a Fabric profile JSON, caching it locally and falling back to cache offline
/// (including auto-selected Fabric when `loader_version` is empty).
pub async fn fetch_fabric_profile(
    http: &HttpClient,
    paths: &KosterPaths,
    mc_version: &str,
    loader_version: &str,
) -> Result<FabricProfile> {
    let mc_ver = mc_version.trim().to_string();
    let requested = loader_version.trim();

    let resolved_loader = match resolve_fabric_loader_version(http, &mc_ver, requested).await {
        Ok(ver) => ver,
        Err(err) if requested.is_empty() => {
            let paths_c = paths.clone();
            let mc_c = mc_ver.clone();
            if let Ok(Some(cached_path)) =
                tokio::task::spawn_blocking(move || find_cached_fabric_profile(&paths_c, &mc_c))
                    .await
            {
                warn!(
                    mc_version = %mc_ver,
                    cache = %cached_path.display(),
                    error = %err,
                    "meta.fabricmc.net unreachable in auto mode; using cached Fabric profile"
                );
                let bytes = tokio::fs::read(&cached_path).await?;
                let cached: FabricProfile = serde_json::from_slice(&bytes)?;
                return Ok(cached);
            }
            return Err(err);
        }
        Err(err) => return Err(err),
    };

    let cache_path = paths
        .versions_dir()
        .join(format!("fabric-loader-{resolved_loader}-{mc_ver}"))
        .join("profile.json");

    let url = format!("{FABRIC_META_BASE_URL}/v2/versions/loader/{mc_ver}/{resolved_loader}/profile/json");

    match http.get_json::<FabricProfile>(&url).await {
        Ok(profile) => {
            let profile_clone = profile.clone();
            let cache_clone = cache_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(err) = write_json_atomic(&cache_clone, &profile_clone) {
                    warn!(error = %err, "Failed to cache Fabric profile JSON");
                }
            })
            .await;
            Ok(profile)
        }
        Err(err) => match tokio::fs::read(&cache_path).await {
            Ok(bytes) => {
                warn!(
                    error = %err,
                    cache = %cache_path.display(),
                    "Failed to fetch Fabric profile; using cached copy"
                );
                let cached: FabricProfile = serde_json::from_slice(&bytes)?;
                Ok(cached)
            }
            Err(_) => Err(err),
        },
    }
}

pub fn resolve_single_library(
    lib: &LibraryEntry,
    platform: Platform,
    features: &LaunchFeatures,
) -> Result<Vec<ResolvedLibrary>> {
    if !evaluate_rules(&lib.rules, platform, features) {
        return Ok(Vec::new());
    }

    let coord = MavenCoordinate::parse(&lib.name)?;
    let mut resolved = Vec::new();

    // 1. Primary artifact (classpath JAR)
    let has_artifact_entry = lib
        .downloads
        .as_ref()
        .and_then(|d| d.artifact.as_ref())
        .is_some();

    if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
        let rel_path = artifact
            .path
            .clone()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| coord.relative_path());
        // Preserve libraries with empty `url: ""` (e.g. processor-generated Forge/NeoForge jars)
        let url = if artifact.url.trim().is_empty() {
            None
        } else {
            Some(artifact.url.clone())
        };
        let sha1 = artifact.sha1.clone().filter(|s| !s.trim().is_empty());
        resolved.push(ResolvedLibrary {
            name: lib.name.clone(),
            key: coord.dedup_key(),
            relative_path: rel_path,
            url,
            sha1,
            is_native: false,
            extract_exclude: Vec::new(),
        });
    } else if lib.natives.is_none() || lib.url.is_some() {
        // Maven-style library without `downloads` object (Fabric profiles / legacy Forge)
        let url = match lib.url.as_deref() {
            Some(raw) if raw.trim().is_empty() => None,
            other => Some(coord.download_url(other)),
        };
        let sha1 = lib.sha1.clone().filter(|s| !s.trim().is_empty());
        resolved.push(ResolvedLibrary {
            name: lib.name.clone(),
            key: coord.dedup_key(),
            relative_path: coord.relative_path(),
            url,
            sha1,
            is_native: false,
            extract_exclude: Vec::new(),
        });
    }

    // 2. Legacy natives classifier (e.g. Minecraft 1.12.2 `natives` + `downloads.classifiers`)
    if let Some(natives_map) = &lib.natives
        && let Some(raw_classifier) = natives_map.get(platform.os.mojang_name())
    {
        let classifier = raw_classifier.replace("${arch}", platform.arch.bits_str());
        if let Some(native_art) = lib
            .downloads
            .as_ref()
            .and_then(|d| d.classifiers.get(&classifier))
        {
            let native_coord = MavenCoordinate {
                classifier: Some(classifier.clone()),
                ..coord.clone()
            };
            let rel_path = native_art
                .path
                .clone()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| native_coord.relative_path());

            let exclude = lib
                .extract
                .as_ref()
                .map(|e| e.exclude.clone())
                .unwrap_or_default();

            let url = if native_art.url.trim().is_empty() {
                None
            } else {
                Some(native_art.url.clone())
            };
            let sha1 = native_art.sha1.clone().filter(|s| !s.trim().is_empty());

            resolved.push(ResolvedLibrary {
                name: format!("{}:{classifier}", lib.name),
                key: native_coord.dedup_key(),
                relative_path: rel_path,
                url,
                sha1,
                is_native: true,
                extract_exclude: exclude,
            });
        } else if !has_artifact_entry {
            warn!(
                library = %lib.name,
                classifier = %classifier,
                "Legacy native classifier listed in manifest but missing in downloads.classifiers"
            );
        }
    }

    Ok(resolved)
}

/// Resolves and merges Vanilla and loader overlay libraries for `platform`, giving strict priority
/// to overlay libraries (Fabric / Forge / NeoForge) when `(group, artifact, classifier)` matches.
pub fn merge_libraries(
    vanilla_libs: &[LibraryEntry],
    overlay_libs: &[LibraryEntry],
    platform: Platform,
    features: &LaunchFeatures,
) -> Result<Vec<ResolvedLibrary>> {
    let mut merged: Vec<ResolvedLibrary> = Vec::new();
    let mut index_by_key: HashMap<LibraryKey, usize> = HashMap::new();

    // Insert overlay libraries first so they take priority on the classpath
    for lib in overlay_libs {
        for item in resolve_single_library(lib, platform, features)? {
            if let Some(&idx) = index_by_key.get(&item.key) {
                merged[idx] = item;
            } else {
                let idx = merged.len();
                index_by_key.insert(item.key.clone(), idx);
                merged.push(item);
            }
        }
    }

    // Add Vanilla libraries only if no overlay library already claimed the same (group, artifact, classifier)
    for lib in vanilla_libs {
        for item in resolve_single_library(lib, platform, features)? {
            if !index_by_key.contains_key(&item.key) {
                let idx = merged.len();
                index_by_key.insert(item.key.clone(), idx);
                merged.push(item);
            }
        }
    }

    Ok(merged)
}

/// Merged launch-ready version metadata combining Vanilla base and optional mod loader overlay.
#[derive(Debug, Clone)]
pub struct MergedVersion {
    pub version_name: String,
    pub mc_version: String,
    pub version_type: String,
    pub main_class: String,
    pub jvm_arguments: Vec<crate::minecraft::manifest::ArgumentEntry>,
    pub game_arguments: Vec<crate::minecraft::manifest::ArgumentEntry>,
    pub legacy_minecraft_arguments: Option<String>,
    pub libraries: Vec<ResolvedLibrary>,
    pub client_jar_url: String,
    pub client_jar_sha1: String,
    pub asset_index_ref: Option<crate::minecraft::manifest::AssetIndexRef>,
    pub assets_name: String,
    pub required_java_major: u32,
}

/// Merges a Vanilla [`VersionDetails`] with an optional [`LoaderProfileOverlay`] (Fabric/Forge/NeoForge).
pub fn merge_version_with_overlay(
    vanilla: &VersionDetails,
    overlay: Option<&LoaderProfileOverlay>,
    platform: Platform,
    features: &LaunchFeatures,
) -> Result<MergedVersion> {
    let client_download = vanilla
        .downloads
        .as_ref()
        .and_then(|d| d.client.as_ref())
        .ok_or_else(|| {
            KosterError::LaunchError(format!(
                "Version '{}' manifest is missing client JAR download metadata",
                vanilla.id
            ))
        })?;

    let overlay_libs = overlay.map(|o| o.libraries.as_slice()).unwrap_or(&[]);
    let libraries = merge_libraries(&vanilla.libraries, overlay_libs, platform, features)?;

    let mut jvm_arguments = vanilla
        .arguments
        .as_ref()
        .map(|a| a.jvm.clone())
        .unwrap_or_default();
    let mut game_arguments = vanilla
        .arguments
        .as_ref()
        .map(|a| a.game.clone())
        .unwrap_or_default();

    if let Some(ov) = overlay
        && let Some(ov_args) = &ov.arguments
    {
        jvm_arguments.extend(ov_args.jvm.clone());
        game_arguments.extend(ov_args.game.clone());
    }

    // For legacy Forge (e.g. 1.12.2), overlay minecraftArguments replaces vanilla's
    let legacy_minecraft_arguments = overlay
        .and_then(|o| o.minecraft_arguments.clone())
        .or_else(|| vanilla.minecraft_arguments.clone());

    let assets_name = vanilla
        .asset_index
        .as_ref()
        .map(|a| a.id.clone())
        .or_else(|| vanilla.assets.clone())
        .unwrap_or_else(|| "legacy".to_string());

    Ok(MergedVersion {
        version_name: overlay
            .map(|o| o.id.clone())
            .unwrap_or_else(|| vanilla.id.clone()),
        mc_version: vanilla.id.clone(),
        version_type: if vanilla.version_type.is_empty() {
            "release".to_string()
        } else {
            vanilla.version_type.clone()
        },
        main_class: overlay
            .map(|o| o.main_class.clone())
            .unwrap_or_else(|| vanilla.main_class.clone()),
        jvm_arguments,
        game_arguments,
        legacy_minecraft_arguments,
        libraries,
        client_jar_url: client_download.url.clone(),
        client_jar_sha1: client_download.sha1.clone(),
        asset_index_ref: vanilla.asset_index.clone(),
        assets_name,
        required_java_major: vanilla.required_java_major(),
    })
}

/// Backwards-compatible helper delegating to [`merge_version_with_overlay`].
pub fn merge_version_with_fabric(
    vanilla: &VersionDetails,
    fabric: Option<&FabricProfile>,
    platform: Platform,
    features: &LaunchFeatures,
) -> Result<MergedVersion> {
    merge_version_with_overlay(vanilla, fabric, platform, features)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft::manifest::{LibraryArtifact, LibraryDownloads};
    use crate::minecraft::rules::{ArchKind, OsKind};
    use tempfile::tempdir;

    fn simple_lib(name: &str, url: Option<&str>) -> LibraryEntry {
        LibraryEntry {
            name: name.to_string(),
            url: url.map(str::to_string),
            sha1: None,
            size: None,
            downloads: None,
            natives: None,
            extract: None,
            rules: Vec::new(),
        }
    }

    #[test]
    fn maven_coordinate_parsing_and_paths() {
        let asm = MavenCoordinate::parse("org.ow2.asm:asm:9.10.1").unwrap();
        assert_eq!(
            asm.relative_path(),
            "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );
        assert_eq!(
            asm.download_url(Some("https://maven.fabricmc.net/")),
            "https://maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );

        let lwjgl_native =
            MavenCoordinate::parse("org.lwjgl:lwjgl:3.3.3:natives-linux").unwrap();
        assert_eq!(
            lwjgl_native.relative_path(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar"
        );
        assert_eq!(lwjgl_native.classifier.as_deref(), Some("natives-linux"));
        assert!(MavenCoordinate::parse("broken-coord").is_err());
    }

    #[test]
    fn merge_libraries_deduplicates_fabric_over_vanilla_and_keeps_empty_url_jars() {
        let platform = Platform {
            os: OsKind::Linux,
            arch: ArchKind::X86_64,
        };
        let features = LaunchFeatures::default();

        let vanilla = vec![
            simple_lib("org.ow2.asm:asm:9.6", None),
            simple_lib("org.lwjgl:lwjgl:3.3.3", None),
            simple_lib("org.lwjgl:lwjgl:3.3.3:natives-linux", None),
            simple_lib("com.google.guava:guava:32.1.2-jre", None),
        ];

        let overlay = vec![
            simple_lib("org.ow2.asm:asm:9.10.1", Some("https://maven.fabricmc.net/")),
            simple_lib(
                "net.fabricmc:fabric-loader:0.16.10",
                Some("https://maven.fabricmc.net/"),
            ),
            // Forge/NeoForge style library generated locally by processor (url == "")
            LibraryEntry {
                name: "net.minecraftforge:forge:1.20.1-47.4.28:client".to_string(),
                url: None,
                sha1: None,
                size: None,
                downloads: Some(LibraryDownloads {
                    artifact: Some(LibraryArtifact {
                        path: Some(
                            "net/minecraftforge/forge/1.20.1-47.4.28/forge-1.20.1-47.4.28-client.jar"
                                .to_string(),
                        ),
                        sha1: None,
                        size: None,
                        url: String::new(),
                    }),
                    classifiers: HashMap::new(),
                }),
                natives: None,
                extract: None,
                rules: Vec::new(),
            },
        ];

        let merged = merge_libraries(&vanilla, &overlay, platform, &features).unwrap();

        // ASM 9.10.1 from overlay must replace ASM 9.6 from Vanilla
        let asm_entries: Vec<_> = merged
            .iter()
            .filter(|l| l.key.0 == "org.ow2.asm" && l.key.1 == "asm")
            .collect();
        assert_eq!(asm_entries.len(), 1);
        assert_eq!(asm_entries[0].name, "org.ow2.asm:asm:9.10.1");
        assert!(
            asm_entries[0]
                .url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://maven.fabricmc.net/"))
        );

        // Library with empty url: "" MUST stay on classpath with url == None
        let local_forge = merged
            .iter()
            .find(|l| l.name == "net.minecraftforge:forge:1.20.1-47.4.28:client")
            .unwrap();
        assert_eq!(local_forge.url, None);

        // Distinct classifiers for org.lwjgl:lwjgl must BOTH remain present
        let lwjgl_entries: Vec<_> = merged
            .iter()
            .filter(|l| l.key.0 == "org.lwjgl" && l.key.1 == "lwjgl")
            .collect();
        assert_eq!(lwjgl_entries.len(), 2);
        assert!(lwjgl_entries.iter().any(|l| l.key.2.is_none()));
        assert!(
            lwjgl_entries
                .iter()
                .any(|l| l.key.2.as_deref() == Some("natives-linux"))
        );
    }

    #[test]
    fn find_cached_fabric_profile_picks_latest_cached_version_for_mc() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();

        for ver in ["0.16.5", "0.16.10", "0.15.11"] {
            let dir = paths
                .versions_dir()
                .join(format!("fabric-loader-{ver}-1.21.4"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("profile.json"), "{}").unwrap();
        }
        // Different MC version should be ignored
        let other = paths.versions_dir().join("fabric-loader-0.99.0-1.20.1");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("profile.json"), "{}").unwrap();

        let found = find_cached_fabric_profile(&paths, "1.21.4").unwrap();
        assert!(
            found
                .to_string_lossy()
                .contains("fabric-loader-0.16.10-1.21.4")
        );
    }
}
