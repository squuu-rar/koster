use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Semaphore, mpsc};
use tracing::{debug, info, warn};

use crate::error::{KosterError, Result};
use crate::fs_util::{
    sanitize_archive_entry_path, strip_appimage_env_from_tokio, write_json_atomic,
};
use crate::minecraft::fabric::{
    LoaderProfileOverlay, MavenCoordinate, resolve_single_library,
};
use crate::minecraft::launch::{
    LaunchCancelToken, LaunchEvent, check_cancelled, download_batch_parallel, emit_event,
    run_cancellable, wait_for_cancel,
};
use crate::minecraft::manifest::LibraryEntry;
use crate::minecraft::rules::{LaunchFeatures, OsKind, Platform};
use crate::net::{ExpectedHash, HttpClient, verify_file_hash};
use crate::paths::KosterPaths;

pub const NEOFORGE_VERSIONS_URL: &str =
    "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
pub const FORGE_PROMOTIONS_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

const INSTALLED_MARKER_FILE: &str = ".installed.json";
const VERSION_JSON_FILE: &str = "version.json";

/// Discriminator for Forge vs NeoForge headless installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeLikeKind {
    Forge,
    NeoForge,
}

impl ForgeLikeKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
        }
    }
}

#[derive(Debug, Deserialize)]
struct NeoForgeVersionsResponse {
    versions: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ForgePromotionsResponse {
    promos: HashMap<String, String>,
}

/// Modern & legacy Forge/NeoForge `install_profile.json` schema.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProfile {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub minecraft: Option<String>,
    #[serde(default)]
    pub json: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub data: HashMap<String, DataEntry>,
    #[serde(default)]
    pub processors: Vec<ProcessorSpec>,
    #[serde(default)]
    pub libraries: Vec<LibraryEntry>,
    // Legacy Forge (e.g. 1.12.2) fields
    #[serde(default)]
    pub install: Option<LegacyForgeInstall>,
    #[serde(default)]
    pub version_info: Option<LoaderProfileOverlay>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyForgeInstall {
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DataEntry {
    pub client: String,
    #[serde(default)]
    pub server: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProcessorSpec {
    #[serde(default)]
    pub sides: Vec<String>,
    pub jar: String,
    #[serde(default)]
    pub classpath: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub outputs: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstalledMarker {
    profile_id: String,
    expected_files: Vec<PathBuf>,
}

/// Computes the NeoForge Maven version prefix for a Minecraft version.
///
/// - `"1.21"` -> `"21.0."`
/// - `"1.21.4"` -> `"21.4."`
/// - `"26.4"` -> `"26.4."`
pub fn neoforge_prefix_for_mc(mc_version: &str) -> String {
    let trimmed = mc_version.trim();
    if let Some(rest) = trimmed.strip_prefix("1.") {
        if rest.contains('.') {
            format!("{rest}.")
        } else {
            format!("{rest}.0.")
        }
    } else {
        format!("{trimmed}.")
    }
}

/// Picks the latest stable NeoForge version (without `-beta`/`-alpha`), falling back to the newest.
pub fn pick_recommended_neoforge_version(versions_newest_first: &[String]) -> Option<String> {
    versions_newest_first
        .iter()
        .find(|v| {
            let low = v.to_ascii_lowercase();
            !low.contains("-beta") && !low.contains("-alpha")
        })
        .or_else(|| versions_newest_first.first())
        .cloned()
}

/// Builds the official NeoForge installer JAR URL.
pub fn neoforge_installer_url(version: &str) -> String {
    let v = version.trim();
    format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar")
}

/// Fetches matching NeoForge release versions for `mc_version`, newest first.
pub async fn fetch_neoforge_versions(
    http: &HttpClient,
    mc_version: &str,
) -> Result<Vec<String>> {
    let prefix = neoforge_prefix_for_mc(mc_version);
    let resp: NeoForgeVersionsResponse = http.get_json(NEOFORGE_VERSIONS_URL).await?;
    let mut matching: Vec<String> = resp
        .versions
        .into_iter()
        .filter(|v| v.starts_with(&prefix))
        .collect();
    matching.reverse();
    Ok(matching)
}

/// Normalizes a Forge version into full `{mc_version}-{forge_version}` form without duplicating prefix.
pub fn normalize_forge_version(mc_version: &str, raw_ver: &str) -> String {
    let mc = mc_version.trim();
    let ver = raw_ver.trim();
    let prefix = format!("{mc}-");
    if ver.starts_with(&prefix) {
        ver.to_string()
    } else {
        format!("{mc}-{ver}")
    }
}

/// Builds the official Forge installer JAR URL for a normalized `{mc}-{forge}` version.
pub fn forge_installer_url(full_version: &str) -> String {
    let v = full_version.trim();
    format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{v}/forge-{v}-installer.jar")
}

/// Fetches recommended and latest Forge versions for `mc_version` from Forge's `promotions_slim.json`.
pub async fn fetch_forge_versions(http: &HttpClient, mc_version: &str) -> Result<Vec<String>> {
    let mc = mc_version.trim();
    let resp: ForgePromotionsResponse = http.get_json(FORGE_PROMOTIONS_URL).await?;
    let mut out = Vec::new();

    for suffix in ["recommended", "latest"] {
        let key = format!("{mc}-{suffix}");
        if let Some(raw) = resp.promos.get(&key) {
            let full = normalize_forge_version(mc, raw);
            if !out.contains(&full) {
                out.push(full);
            }
        }
    }

    Ok(out)
}

/// Reads `Main-Class` from `META-INF/MANIFEST.MF` inside a JAR, properly unfolding continuation lines.
pub fn read_jar_main_class(jar_path: &Path) -> Result<String> {
    let file = File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| {
        KosterError::ArchiveError(format!(
            "Failed to open processor JAR '{}': {err}",
            jar_path.display()
        ))
    })?;

    let mut manifest_entry = archive.by_name("META-INF/MANIFEST.MF").map_err(|err| {
        KosterError::ArchiveError(format!(
            "JAR '{}' is missing META-INF/MANIFEST.MF: {err}",
            jar_path.display()
        ))
    })?;

    let mut content = String::new();
    manifest_entry.read_to_string(&mut content)?;

    parse_manifest_main_class(&content).ok_or_else(|| {
        KosterError::ArchiveError(format!(
            "META-INF/MANIFEST.MF in '{}' has no Main-Class entry",
            jar_path.display()
        ))
    })
}

/// Parses `Main-Class` from JAR manifest text, unfolding RFC continuation lines starting with `' '`.
pub fn parse_manifest_main_class(manifest_text: &str) -> Option<String> {
    let mut logical_lines: Vec<String> = Vec::new();
    for raw_line in manifest_text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(last) = logical_lines.last_mut() {
                last.push_str(cont);
            }
        } else {
            logical_lines.push(line.to_string());
        }
    }

    for line in logical_lines {
        if let Some((key, val)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("Main-Class")
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }

    None
}

/// Returns whether a processor specification should execute on the `"client"` side.
pub fn should_run_processor_on_client(sides: &[String]) -> bool {
    sides.is_empty() || sides.iter().any(|s| s.eq_ignore_ascii_case("client"))
}

fn maven_coord_to_library_path(coord_str: &str, libraries_dir: &Path) -> Result<PathBuf> {
    let coord = MavenCoordinate::parse(coord_str)?;
    let mut dest = libraries_dir.to_path_buf();
    for seg in coord.relative_path().split('/') {
        if !seg.is_empty() {
            dest.push(seg);
        }
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(dest)
}

/// Expands a single Forge/NeoForge processor argument or output token:
/// - `[group:artifact:version[:classifier][@ext]]` -> path inside `libraries_dir`
/// - `'literal'` -> unquoted string
/// - `{VAR}` -> substituted from `vars`
pub fn expand_processor_token(
    token: &str,
    vars: &HashMap<String, String>,
    libraries_dir: &Path,
) -> Result<String> {
    let trimmed = token.trim();

    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        let path = maven_coord_to_library_path(inner, libraries_dir)?;
        return Ok(path.to_string_lossy().into_owned());
    }

    if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        return Ok(trimmed[1..trimmed.len() - 1].to_string());
    }

    let mut out = trimmed.to_string();
    for (k, v) in vars {
        let placeholder = format!("{{{k}}}");
        if out.contains(&placeholder) {
            out = out.replace(&placeholder, v);
        }
    }

    // In case a variable expanded to a `[maven:coord]` or `'literal'`
    if out.starts_with('[') && out.ends_with(']') && out.len() >= 2 {
        let inner = &out[1..out.len() - 1];
        let path = maven_coord_to_library_path(inner, libraries_dir)?;
        return Ok(path.to_string_lossy().into_owned());
    }
    if out.starts_with('\'') && out.ends_with('\'') && out.len() >= 2 {
        return Ok(out[1..out.len() - 1].to_string());
    }

    Ok(out)
}

/// Resolves the `data` map of an `install_profile.json` for client execution,
/// extracting `/...` resources from `installer_jar` into `work_dir` safely.
pub fn resolve_data_variables(
    data: &HashMap<String, DataEntry>,
    builtins: HashMap<String, String>,
    installer_jar: Option<&Path>,
    work_dir: &Path,
    libraries_dir: &Path,
) -> Result<(HashMap<String, String>, Vec<PathBuf>)> {
    let mut vars = builtins;
    let mut candidate_outputs = Vec::new();

    for (key, entry) in data {
        let raw = entry.client.trim();
        if raw.starts_with('[') && raw.ends_with(']') && raw.len() >= 2 {
            let inner = &raw[1..raw.len() - 1];
            let path = maven_coord_to_library_path(inner, libraries_dir)?;
            candidate_outputs.push(path.clone());
            vars.insert(key.clone(), path.to_string_lossy().into_owned());
        } else if raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2 {
            vars.insert(key.clone(), raw[1..raw.len() - 1].to_string());
        } else if let Some(jar_rel) = raw.strip_prefix('/') {
            let rel = sanitize_archive_entry_path(jar_rel)?;
            let extracted_path = work_dir.join(&rel);
            if let Some(jar_path) = installer_jar {
                extract_single_zip_entry(jar_path, jar_rel, &extracted_path)?;
            }
            vars.insert(key.clone(), extracted_path.to_string_lossy().into_owned());
        } else {
            vars.insert(key.clone(), raw.to_string());
        }
    }

    Ok((vars, candidate_outputs))
}

fn extract_single_zip_entry(jar_path: &Path, entry_name: &str, dest_path: &Path) -> Result<()> {
    let file = File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| KosterError::ArchiveError(format!("Failed to open installer JAR: {err}")))?;

    let mut entry = archive.by_name(entry_name).map_err(|err| {
        KosterError::ArchiveError(format!(
            "Installer JAR missing entry '{entry_name}': {err}"
        ))
    })?;

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = File::create(dest_path)?;
    io::copy(&mut entry, &mut out)?;
    Ok(())
}

fn read_installer_metadata_and_extract_maven(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<(InstallProfile, LoaderProfileOverlay)> {
    let file = File::open(installer_jar)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| KosterError::ArchiveError(format!("Failed to open installer JAR: {err}")))?;

    // 1. Read install_profile.json
    let profile: InstallProfile = {
        let mut entry = archive.by_name("install_profile.json").map_err(|err| {
            KosterError::ArchiveError(format!("Installer missing install_profile.json: {err}"))
        })?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)?
    };

    // 2. Read version.json (modern) or embedded versionInfo (legacy Forge 1.12.2)
    let overlay: LoaderProfileOverlay = if let Some(json_ref) = &profile.json {
        let entry_name = json_ref.trim().trim_start_matches('/');
        let mut entry = archive.by_name(entry_name).map_err(|err| {
            KosterError::ArchiveError(format!(
                "Installer missing version JSON '{entry_name}': {err}"
            ))
        })?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)?
    } else if let Some(legacy_info) = &profile.version_info {
        legacy_info.clone()
    } else {
        return Err(KosterError::ArchiveError(
            "install_profile.json contains neither 'json' nor 'versionInfo'".to_string(),
        ));
    };

    // 3. Extract any embedded `maven/<rel_path>` artifacts into `<libraries_dir>` safely
    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|err| {
            KosterError::ArchiveError(format!("Failed to read installer entry #{idx}: {err}"))
        })?;
        let raw_name = entry
            .name()
            .map_err(|err| {
                KosterError::ArchiveError(format!(
                    "Failed to read installer entry #{idx} name: {err}"
                ))
            })?
            .into_owned();

        let Some(maven_rel) = raw_name.strip_prefix("maven/") else {
            continue;
        };
        if entry.is_dir() || maven_rel.is_empty() || raw_name.ends_with('/') {
            continue;
        }

        let safe_rel = sanitize_archive_entry_path(maven_rel)?;
        if safe_rel.as_os_str().is_empty() {
            continue;
        }
        let dest = libraries_dir.join(&safe_rel);
        if dest.is_file() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&dest)?;
        io::copy(&mut entry, &mut out)?;
    }

    // 4. Legacy Forge 1.12.2: extract universal jar (`install.filePath`) to Maven coordinate (`install.path`)
    if let Some(legacy) = &profile.install
        && let (Some(file_path), Some(coord_raw)) = (&legacy.file_path, &legacy.path)
    {
        let dest = maven_coord_to_library_path(coord_raw, libraries_dir)?;
        if !dest.is_file() {
            let entry_name = file_path.trim().trim_start_matches('/');
            let mut entry = archive.by_name(entry_name).map_err(|err| {
                KosterError::ArchiveError(format!(
                    "Legacy Forge installer missing '{entry_name}': {err}"
                ))
            })?;
            let mut out = File::create(&dest)?;
            io::copy(&mut entry, &mut out)?;
        }
    }

    Ok((profile, overlay))
}

fn check_cached_installation(
    paths: &KosterPaths,
    profile_id: &str,
) -> Option<LoaderProfileOverlay> {
    let dir = paths.versions_dir().join(profile_id);
    let marker_path = dir.join(INSTALLED_MARKER_FILE);
    let version_path = dir.join(VERSION_JSON_FILE);

    if !marker_path.is_file() || !version_path.is_file() {
        return None;
    }

    let marker_bytes = fs::read(&marker_path).ok()?;
    let marker: InstalledMarker = serde_json::from_slice(&marker_bytes).ok()?;
    if marker.profile_id != profile_id {
        return None;
    }

    if !marker.expected_files.iter().all(|p| p.is_file()) {
        return None;
    }

    let version_bytes = fs::read(&version_path).ok()?;
    serde_json::from_slice(&version_bytes).ok()
}

fn find_any_cached_profile(
    paths: &KosterPaths,
    kind: ForgeLikeKind,
    mc_version: &str,
) -> Option<LoaderProfileOverlay> {
    let dir_prefix = match kind {
        ForgeLikeKind::NeoForge => format!("neoforge-{}", neoforge_prefix_for_mc(mc_version)),
        ForgeLikeKind::Forge => format!("forge-{}-", mc_version.trim()),
    };

    let entries = fs::read_dir(paths.versions_dir()).ok()?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with(&dir_prefix))
        .collect();
    names.sort();
    names.reverse();

    for name in names {
        if let Some(overlay) = check_cached_installation(paths, &name) {
            return Some(overlay);
        }
    }

    None
}

/// Installs (or loads from verified cache) a Forge or NeoForge mod loader profile headlessly.
#[allow(clippy::too_many_arguments)]
pub async fn install_forge_like(
    http: &HttpClient,
    paths: &KosterPaths,
    kind: ForgeLikeKind,
    mc_version: &str,
    requested_version: &str,
    java_binary: &Path,
    client_jar: &Path,
    max_concurrent_downloads: usize,
    cancel: &LaunchCancelToken,
    events: &mpsc::Sender<LaunchEvent>,
) -> Result<LoaderProfileOverlay> {
    let mc_ver = mc_version.trim().to_string();
    let req = requested_version.trim();

    // 1. Resolve loader version (with offline cache fallback if auto)
    let resolved_version = if !req.is_empty() {
        match kind {
            ForgeLikeKind::NeoForge => req.to_string(),
            ForgeLikeKind::Forge => normalize_forge_version(&mc_ver, req),
        }
    } else {
        emit_event(
            events,
            LaunchEvent::Stage {
                label: format!("Поиск версии {} для MC {mc_ver}...", kind.display_name()),
                current: 0,
                total: 1,
            },
        )
        .await;

        let fetch_res: Result<Option<String>> = match kind {
            ForgeLikeKind::NeoForge => run_cancellable(cancel, async {
                let versions = fetch_neoforge_versions(http, &mc_ver).await?;
                Ok(pick_recommended_neoforge_version(&versions))
            })
            .await,
            ForgeLikeKind::Forge => run_cancellable(cancel, async {
                let versions = fetch_forge_versions(http, &mc_ver).await?;
                Ok(versions.into_iter().next())
            })
            .await,
        };

        match fetch_res {
            Ok(Some(v)) => v,
            Ok(None) => {
                return Err(KosterError::LaunchError(format!(
                    "Нет доступных версий {} для Minecraft {mc_ver}",
                    kind.display_name()
                )));
            }
            Err(err) => {
                let paths_c = paths.clone();
                let mc_c = mc_ver.clone();
                if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
                    find_any_cached_profile(&paths_c, kind, &mc_c)
                })
                .await
                {
                    warn!(
                        loader = kind.display_name(),
                        mc = %mc_ver,
                        error = %err,
                        "Using cached Forge/NeoForge installation while offline"
                    );
                    return Ok(cached);
                }
                return Err(err);
            }
        }
    };

    let profile_id = match kind {
        ForgeLikeKind::NeoForge => format!("neoforge-{resolved_version}"),
        ForgeLikeKind::Forge => format!("forge-{resolved_version}"),
    };

    // 2. Fast path: verify cached installation marker and expected processor outputs
    {
        let paths_c = paths.clone();
        let pid_c = profile_id.clone();
        if let Ok(Some(cached)) =
            tokio::task::spawn_blocking(move || check_cached_installation(&paths_c, &pid_c)).await
        {
            info!(profile_id = %profile_id, "Using cached {} installation", kind.display_name());
            return Ok(cached);
        }
    }

    check_cancelled(cancel)?;

    // 3. Download installer JAR
    let installer_url = match kind {
        ForgeLikeKind::NeoForge => neoforge_installer_url(&resolved_version),
        ForgeLikeKind::Forge => forge_installer_url(&resolved_version),
    };
    let installer_filename = format!("{profile_id}-installer.jar");
    let installer_path = paths
        .cache_dir()
        .join("installers")
        .join(&installer_filename);

    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("Скачивание установщика {} {resolved_version}...", kind.display_name()),
            current: 0,
            total: 1,
        },
    )
    .await;

    run_cancellable(
        cancel,
        http.download_file(&installer_url, &installer_path, None, None),
    )
    .await?;

    check_cancelled(cancel)?;

    // 4. Parse install_profile.json & version.json + extract embedded maven/ files
    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("Распаковка установщика {}...", kind.display_name()),
            current: 0,
            total: 1,
        },
    )
    .await;

    let installer_for_read = installer_path.clone();
    let libs_dir = paths.libraries_dir();
    let (install_profile, overlay) = run_cancellable(cancel, async move {
        tokio::task::spawn_blocking(move || {
            read_installer_metadata_and_extract_maven(&installer_for_read, &libs_dir)
        })
        .await
        .map_err(|err| KosterError::Io(io::Error::other(err.to_string())))?
    })
    .await?;

    check_cancelled(cancel)?;

    // 5. Download install_profile.libraries in parallel
    let platform = Platform::current();
    let features = LaunchFeatures::default();
    let libs_root = paths.libraries_dir();
    let mut installer_lib_jobs: Vec<(String, PathBuf, Option<ExpectedHash>)> = Vec::new();

    for lib in &install_profile.libraries {
        for item in resolve_single_library(lib, platform, &features)? {
            if let Some(url) = item.url {
                let mut dest = libs_root.clone();
                for seg in item.relative_path.split('/') {
                    if !seg.is_empty() {
                        dest.push(seg);
                    }
                }
                installer_lib_jobs.push((url, dest, item.sha1.as_deref().map(ExpectedHash::sha1)));
            }
        }
    }

    if !installer_lib_jobs.is_empty() {
        let sem = Arc::new(Semaphore::new(max_concurrent_downloads.max(1)));
        download_batch_parallel(
            http,
            installer_lib_jobs,
            sem,
            cancel,
            events,
            "Скачивание библиотек установщика",
            1,
        )
        .await?;
    }

    check_cancelled(cancel)?;

    // 6. Resolve `data` variables & extract `/...` resources from installer JAR
    let work_dir = paths.cache_dir().join("installer-work").join(&profile_id);
    let mut builtins = HashMap::new();
    builtins.insert("SIDE".to_string(), "client".to_string());
    builtins.insert(
        "MINECRAFT_JAR".to_string(),
        client_jar.to_string_lossy().into_owned(),
    );
    builtins.insert("MINECRAFT_VERSION".to_string(), mc_ver.clone());
    builtins.insert(
        "ROOT".to_string(),
        paths.data_dir().to_string_lossy().into_owned(),
    );
    builtins.insert(
        "INSTALLER".to_string(),
        installer_path.to_string_lossy().into_owned(),
    );
    builtins.insert(
        "LIBRARY_DIR".to_string(),
        paths.libraries_dir().to_string_lossy().into_owned(),
    );

    let data_clone = install_profile.data.clone();
    let installer_for_data = installer_path.clone();
    let work_dir_c = work_dir.clone();
    let libs_for_data = paths.libraries_dir();

    let (vars, mut expected_file_candidates) = run_cancellable(cancel, async move {
        tokio::task::spawn_blocking(move || {
            resolve_data_variables(
                &data_clone,
                builtins,
                Some(&installer_for_data),
                &work_dir_c,
                &libs_for_data,
            )
        })
        .await
        .map_err(|err| KosterError::Io(io::Error::other(err.to_string())))?
    })
    .await?;

    // 7. Execute client-side processors
    let client_processors: Vec<&ProcessorSpec> = install_profile
        .processors
        .iter()
        .filter(|p| should_run_processor_on_client(&p.sides))
        .collect();

    let total_procs = client_processors.len() as u64;
    let sep = OsKind::current().classpath_separator();

    for (idx, proc_spec) in client_processors.iter().enumerate() {
        check_cancelled(cancel)?;

        let step_num = (idx + 1) as u64;
        emit_event(
            events,
            LaunchEvent::Stage {
                label: format!(
                    "Установка {}: процессор {step_num}/{total_procs}",
                    kind.display_name()
                ),
                current: step_num.saturating_sub(1),
                total: total_procs.max(1),
            },
        )
        .await;

        // Resolve processor outputs `(file_path, expected_sha1)`
        let mut resolved_outputs: Vec<(PathBuf, String)> = Vec::new();
        for (raw_out_key, raw_sha_val) in &proc_spec.outputs {
            let expanded_path = expand_processor_token(raw_out_key, &vars, &libs_root)?;
            let expanded_sha = expand_processor_token(raw_sha_val, &vars, &libs_root)?;
            let out_buf = PathBuf::from(&expanded_path);
            expected_file_candidates.push(out_buf.clone());
            resolved_outputs.push((out_buf, expanded_sha));
        }

        // Skip processor if all declared outputs already exist and match SHA-1
        if !resolved_outputs.is_empty() {
            let outputs_check = resolved_outputs.clone();
            let all_valid = tokio::task::spawn_blocking(move || {
                outputs_check.iter().all(|(p, sha)| {
                    p.is_file()
                        && verify_file_hash(p, &ExpectedHash::sha1(sha)).unwrap_or(false)
                })
            })
            .await
            .unwrap_or(false);

            if all_valid {
                debug!(
                    processor = %proc_spec.jar,
                    step = step_num,
                    "Processor outputs already valid; skipping"
                );
                continue;
            }
        }

        // Build classpath & read Main-Class
        let proc_jar_path = maven_coord_to_library_path(&proc_spec.jar, &libs_root)?;
        let mut cp_parts = vec![proc_jar_path.to_string_lossy().into_owned()];
        for cp_coord in &proc_spec.classpath {
            let p = maven_coord_to_library_path(cp_coord, &libs_root)?;
            cp_parts.push(p.to_string_lossy().into_owned());
        }
        let classpath = cp_parts.join(sep);

        let jar_for_manifest = proc_jar_path.clone();
        let main_class = tokio::task::spawn_blocking(move || read_jar_main_class(&jar_for_manifest))
            .await
            .map_err(|err| KosterError::Io(io::Error::other(err.to_string())))??;

        let mut proc_args = Vec::with_capacity(proc_spec.args.len());
        for raw_arg in &proc_spec.args {
            proc_args.push(expand_processor_token(raw_arg, &vars, &libs_root)?);
        }

        emit_event(
            events,
            LaunchEvent::LogLine {
                is_stderr: false,
                line: format!("[Installer] ({step_num}/{total_procs}) {main_class}"),
            },
        )
        .await;

        let mut cmd = Command::new(java_binary);
        strip_appimage_env_from_tokio(&mut cmd);
        cmd.arg("-cp")
            .arg(&classpath)
            .arg(&main_class)
            .args(&proc_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|err| {
            KosterError::LaunchError(format!(
                "Failed to spawn installer processor '{main_class}': {err}"
            ))
        })?;

        let stdout_task = child.stdout.take().map(|stdout| {
            let tx = events.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx
                        .send(LaunchEvent::LogLine {
                            is_stderr: false,
                            line: format!("[Installer] {line}"),
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });

        let stderr_task = child.stderr.take().map(|stderr| {
            let tx = events.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx
                        .send(LaunchEvent::LogLine {
                            is_stderr: true,
                            line: format!("[Installer] {line}"),
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });

        let mut cancel_rx = cancel.subscribe();
        let status = tokio::select! {
            res = child.wait() => res?,
            () = wait_for_cancel(&mut cancel_rx) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(KosterError::LaunchError(
                    "Установка отменена пользователем".to_string(),
                ));
            }
        };

        if let Some(h) = stdout_task {
            let _ = h.await;
        }
        if let Some(h) = stderr_task {
            let _ = h.await;
        }

        if !status.success() {
            return Err(KosterError::LaunchError(format!(
                "Процессор {} '{main_class}' завершился с кодом {:?}",
                kind.display_name(),
                status.code()
            )));
        }

        // Verify expected SHA-1 outputs after processor completion
        if !resolved_outputs.is_empty() {
            let outputs_verify = resolved_outputs.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                for (out_path, expected_sha) in outputs_verify {
                    if !out_path.is_file() {
                        return Err(KosterError::LaunchError(format!(
                            "Installer processor did not create expected output: {}",
                            out_path.display()
                        )));
                    }
                    crate::net::assert_file_hash(&out_path, &ExpectedHash::sha1(&expected_sha))?;
                }
                Ok(())
            })
            .await
            .map_err(|err| KosterError::Io(io::Error::other(err.to_string())))??;
        }
    }

    // 8. Persist version.json & .installed.json marker with all existing generated files
    let profile_dir = paths.versions_dir().join(&profile_id);
    let overlay_to_save = overlay.clone();
    let profile_id_for_save = profile_id.clone();

    tokio::task::spawn_blocking(move || -> Result<()> {
        let mut seen = HashSet::new();
        let expected_files: Vec<PathBuf> = expected_file_candidates
            .into_iter()
            .filter(|p| p.is_file() && seen.insert(p.clone()))
            .collect();

        write_json_atomic(&profile_dir.join(VERSION_JSON_FILE), &overlay_to_save)?;
        write_json_atomic(
            &profile_dir.join(INSTALLED_MARKER_FILE),
            &InstalledMarker {
                profile_id: profile_id_for_save,
                expected_files,
            },
        )?;
        Ok(())
    })
    .await
    .map_err(|err| KosterError::Io(io::Error::other(err.to_string())))??;

    info!(
        profile_id = %profile_id,
        loader = kind.display_name(),
        "Completed headless mod loader installation"
    );

    Ok(overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    #[test]
    fn neoforge_prefix_version_selection_and_forge_normalization() {
        assert_eq!(neoforge_prefix_for_mc("1.21.4"), "21.4.");
        assert_eq!(neoforge_prefix_for_mc("1.21"), "21.0.");
        assert_eq!(neoforge_prefix_for_mc("26.4"), "26.4.");

        // Prefers latest non-beta/alpha release
        let mixed = vec![
            "21.4.162-beta".to_string(),
            "21.4.161".to_string(),
            "21.4.150".to_string(),
        ];
        assert_eq!(
            pick_recommended_neoforge_version(&mixed).as_deref(),
            Some("21.4.161")
        );

        // Falls back to newest beta if only betas exist
        let betas_only = vec!["26.4.3-beta".to_string(), "26.4.1-beta".to_string()];
        assert_eq!(
            pick_recommended_neoforge_version(&betas_only).as_deref(),
            Some("26.4.3-beta")
        );

        // Forge normalization avoids duplicating MC prefix
        assert_eq!(
            normalize_forge_version("1.20.1", "47.4.28"),
            "1.20.1-47.4.28"
        );
        assert_eq!(
            normalize_forge_version("1.20.1", "1.20.1-47.4.28"),
            "1.20.1-47.4.28"
        );
    }

    #[test]
    fn read_jar_main_class_handles_manifest_continuation_lines() {
        let tmp = tempdir().unwrap();
        let jar_path = tmp.path().join("proc.jar");

        {
            let file = File::create(&jar_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("META-INF/MANIFEST.MF", SimpleFileOptions::default())
                .unwrap();
            // Long Main-Class wrapped across two lines with RFC continuation space
            let manifest = "Manifest-Version: 1.0\r\nMain-Class: net.neoforged.installertools.\r\n ConsoleTool\r\nCreated-By: KosterTest\r\n";
            writer.write_all(manifest.as_bytes()).unwrap();
            writer.finish().unwrap();
        }

        let main_class = read_jar_main_class(&jar_path).unwrap();
        assert_eq!(main_class, "net.neoforged.installertools.ConsoleTool");
    }

    #[test]
    fn processor_variable_substitution_and_side_filtering() {
        let tmp = tempdir().unwrap();
        let libs_dir = tmp.path().join("libraries");
        let work_dir = tmp.path().join("work");
        let installer_jar = tmp.path().join("installer.jar");

        // Build mini installer JAR containing `/data/client.lzma`
        {
            let file = File::create(&installer_jar).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("data/client.lzma", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"lzma-patch-bytes").unwrap();
            writer.finish().unwrap();
        }

        let mut data = HashMap::new();
        data.insert(
            "BINPATCH".to_string(),
            DataEntry {
                client: "/data/client.lzma".to_string(),
                server: None,
            },
        );
        data.insert(
            "MOJMAPS".to_string(),
            DataEntry {
                client: "[net.minecraft:client:1.21.4:mappings@txt]".to_string(),
                server: None,
            },
        );
        data.insert(
            "PATCHED_SHA".to_string(),
            DataEntry {
                client: "'deadbeef0123456789'".to_string(),
                server: None,
            },
        );

        let mut builtins = HashMap::new();
        builtins.insert("MINECRAFT_JAR".to_string(), "/mc/1.21.4.jar".to_string());

        let (vars, candidates) = resolve_data_variables(
            &data,
            builtins,
            Some(&installer_jar),
            &work_dir,
            &libs_dir,
        )
        .unwrap();

        assert_eq!(
            fs::read(work_dir.join("data").join("client.lzma")).unwrap(),
            b"lzma-patch-bytes"
        );
        assert_eq!(vars.get("PATCHED_SHA").map(String::as_str), Some("deadbeef0123456789"));
        assert!(candidates.iter().any(|p| {
            p.to_string_lossy()
                .ends_with("client-1.21.4-mappings.txt")
        }));

        // Expand `{VAR}`, `[maven:coord@txt]`, and `'literal'`
        assert_eq!(
            expand_processor_token("{MINECRAFT_JAR}", &vars, &libs_dir).unwrap(),
            "/mc/1.21.4.jar"
        );
        assert_eq!(
            expand_processor_token("--patch={BINPATCH}", &vars, &libs_dir).unwrap(),
            format!("--patch={}", work_dir.join("data").join("client.lzma").display())
        );
        assert_eq!(
            expand_processor_token("'literal-value'", &vars, &libs_dir).unwrap(),
            "literal-value"
        );
        let expanded_maven =
            expand_processor_token("[net.minecraft:client:1.21.4:mappings@txt]", &vars, &libs_dir)
                .unwrap();
        assert!(expanded_maven.ends_with("client-1.21.4-mappings.txt"));

        // Side filtering
        assert!(should_run_processor_on_client(&[]));
        assert!(should_run_processor_on_client(&["client".to_string()]));
        assert!(!should_run_processor_on_client(&["server".to_string()]));
    }
}
