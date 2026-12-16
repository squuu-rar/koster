use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tracing::{info, warn};
use uuid::Uuid;

use crate::config::AppConfig;
use crate::error::{KosterError, Result};
use crate::fs_util::{sanitize_archive_entry_path, write_bytes_atomic};
use crate::instances::{InstanceConfig, InstanceManager, ModLoader};
use crate::minecraft::launch::LaunchCancelToken;
use crate::mods::curseforge::{
    CURSEFORGE_API_BASE, curseforge_file_page_url, curseforge_files_list_url,
    fetch_curseforge_files_batch_with_base, fetch_curseforge_mods_batch,
    fetch_curseforge_mods_batch_with_base, fetch_curseforge_project_versions,
    resolve_curseforge_api_key, search_curseforge,
};
use crate::mods::local::{
    record_installed_content, record_installed_content_batch, sanitize_download_filename,
};
use crate::mods::media::{MAX_ICON_BYTES, fetch_cached_image_bytes};
use crate::mods::modrinth::{
    MODRINTH_API_BASE, fetch_modrinth_project_details, fetch_modrinth_project_versions,
    fetch_modrinth_projects_batch, lookup_modrinth_files_by_sha1,
    lookup_modrinth_files_by_sha1_with_base, search_modrinth,
};
use crate::mods::types::{
    CatalogCategory, CatalogSort, ContentKind, InstalledModMeta, ModSearchHit, ModSource,
    VersionChannel,
};
use crate::net::{ExpectedHash, HashAlgorithm, HttpClient, compute_file_hash};

/// Archive format of an imported or downloaded modpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModpackFormat {
    ModrinthMrpack,
    CurseForgeZip,
}

impl ModpackFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::ModrinthMrpack => "Modrinth (.mrpack)",
            Self::CurseForgeZip => "CurseForge (.zip)",
        }
    }
}

/// Lightweight preview parsed from a modpack archive prior to installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackPreview {
    pub format: ModpackFormat,
    pub name: String,
    pub version_id: String,
    pub summary: Option<String>,
    pub mc_version: String,
    pub loader: ModLoader,
    pub file_count: usize,
}

/// A CurseForge mod/resource/shader whose author disabled third-party downloads and was not found on Modrinth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualDownloadItem {
    pub mod_name: String,
    pub file_name: String,
    pub target_subdir: String,
    pub expected_sha1: Option<String>,
    pub website_url: String,
    pub source_project_id: Option<String>,
    pub source_file_id: Option<String>,
}

/// Outcome of scanning local Downloads folder(s) for manually downloaded CurseForge files.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManualPickupResult {
    pub picked_up: Vec<ManualDownloadItem>,
    pub remaining: Vec<ManualDownloadItem>,
}

/// Result produced after installing a modpack into a freshly created Koster instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModpackInstallOutcome {
    pub instance: InstanceConfig,
    pub downloaded_files: usize,
    pub modrinth_fallback_files: usize,
    pub extracted_overrides: usize,
    pub pending_manual: Vec<ManualDownloadItem>,
}

/// Streaming progress/completion event emitted during modpack installation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ModpackInstallEvent {
    Stage {
        label: String,
        current: u32,
        total: u32,
    },
    Finished(Box<ModpackInstallOutcome>),
    Cancelled,
    Failed(String),
}

// ---------------------------------------------------------------------------
// Archive Manifest DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrpackIndex {
    name: String,
    #[serde(default)]
    version_id: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    files: Vec<MrpackFile>,
    #[serde(default)]
    dependencies: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct MrpackFile {
    path: String,
    #[serde(default)]
    hashes: MrpackHashes,
    #[serde(default)]
    env: Option<MrpackEnv>,
    #[serde(default)]
    downloads: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct MrpackHashes {
    #[serde(default)]
    sha1: Option<String>,
    #[serde(default)]
    sha512: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MrpackEnv {
    #[serde(default)]
    client: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfManifest {
    name: String,
    #[serde(default)]
    version: String,
    minecraft: CfManifestMinecraft,
    #[serde(default)]
    files: Vec<CfManifestFile>,
    #[serde(default)]
    overrides: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifestMinecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<CfManifestLoader>,
}

#[derive(Debug, Deserialize)]
struct CfManifestLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
struct CfManifestFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "default_true")]
    required: bool,
}

fn default_true() -> bool {
    true
}

// ---------------------------------------------------------------------------
// Manual Downloads Pickup (Prism-Launcher style, strictly read-only on Downloads)
// ---------------------------------------------------------------------------

/// Returns the user's default Downloads folder(s) via `directories::UserDirs`.
pub fn default_download_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(user_dirs) = directories::UserDirs::new() {
        if let Some(dl) = user_dirs.download_dir()
            && dl.is_dir()
        {
            dirs.push(dl.to_path_buf());
        } else {
            let fallback = user_dirs.home_dir().join("Downloads");
            if fallback.is_dir() {
                dirs.push(fallback);
            }
        }
    }
    dirs
}

fn subdir_to_content_kind(subdir: &str) -> Result<ContentKind> {
    match subdir.trim().to_ascii_lowercase().as_str() {
        "mods" => Ok(ContentKind::Mods),
        "resourcepacks" => Ok(ContentKind::ResourcePacks),
        "shaderpacks" => Ok(ContentKind::Shaders),
        other => Err(KosterError::InvalidConfig(format!(
            "Недопустимая целевая папка контента: '{other}'"
        ))),
    }
}

fn cf_class_id_to_subdir(class_id: u32) -> &'static str {
    match class_id {
        12 => "resourcepacks",
        6552 => "shaderpacks",
        _ => "mods",
    }
}

fn lower_extension(path_or_name: &str) -> Option<String> {
    Path::new(path_or_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

/// Non-recursively scans `search_dirs` for `.jar`/`.zip` files matching `pending` items by
/// filename or exact SHA-1 (catching browser-renamed files like `mod (1).jar`), copies matches
/// into the instance without deleting originals, and registers metadata.
pub fn scan_and_pickup_manual_downloads(
    mgr: &InstanceManager,
    instance_id: &str,
    pending: &[ManualDownloadItem],
    search_dirs: &[PathBuf],
) -> Result<ManualPickupResult> {
    let game_dir = mgr.game_dir(instance_id)?;

    // Gather candidate `.jar` / `.zip` regular files (skipping symlinks)
    let mut candidates: Vec<(PathBuf, String, Option<String>)> = Vec::new();
    for dir in search_dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_file() || ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            let Some(fname) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let ext = lower_extension(&fname);
            if !matches!(ext.as_deref(), Some("jar" | "zip")) {
                continue;
            }
            candidates.push((path, fname, ext));
        }
    }

    let mut sha_cache: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut get_sha1 = |path: &PathBuf| -> Option<String> {
        if let Some(cached) = sha_cache.get(path) {
            return cached.clone();
        }
        let computed = compute_file_hash(path, HashAlgorithm::Sha1)
            .ok()
            .map(|h| h.to_ascii_lowercase());
        sha_cache.insert(path.clone(), computed.clone());
        computed
    };

    let mut result = ManualPickupResult::default();

    for item in pending {
        let expected_sha = item
            .expected_sha1
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let expected_ext = lower_extension(&item.file_name);

        // Pass 1: Match by filename (case-insensitive) + optional SHA-1 verification
        let mut matched: Option<(PathBuf, String)> = None;
        for (path, fname, _) in &candidates {
            if fname.eq_ignore_ascii_case(&item.file_name) {
                if let Some(want_sha) = expected_sha.as_deref() {
                    if get_sha1(path).as_deref() == Some(want_sha) {
                        matched = Some((path.clone(), item.file_name.clone()));
                        break;
                    }
                } else {
                    matched = Some((path.clone(), fname.clone()));
                    break;
                }
            }
        }

        // Pass 2: Match by exact SHA-1 among files of the same extension (catches `mod (1).jar`)
        if matched.is_none()
            && let Some(want_sha) = expected_sha.as_deref()
        {
            for (path, _, ext) in &candidates {
                if expected_ext.is_some() && *ext != expected_ext {
                    continue;
                }
                if get_sha1(path).as_deref() == Some(want_sha) {
                    matched = Some((path.clone(), item.file_name.clone()));
                    break;
                }
            }
        }

        // Pass 3: For archived/version-flexible items (`expected_sha1 == None`), accept a newer
        // version matching the normalized mod/file prefix (e.g. `BookOfDragons-1.20.1-2.5.jar`).
        if matched.is_none() && expected_sha.is_none() {
            let file_root = normalized_manual_prefix(&item.file_name);
            let name_base = item.mod_name.split(" (").next().unwrap_or(&item.mod_name);
            let name_root = normalized_manual_prefix(name_base);

            let mut best_cand: Option<(std::time::SystemTime, PathBuf, String)> = None;
            for (path, fname, ext) in &candidates {
                if expected_ext.is_some() && *ext != expected_ext {
                    continue;
                }
                let cand_root = normalized_manual_prefix(fname);
                if cand_root.len() < 4 {
                    continue;
                }
                let matches_file = file_root.len() >= 4
                    && (cand_root == file_root
                        || cand_root.starts_with(&file_root)
                        || file_root.starts_with(&cand_root));
                let matches_name = name_root.len() >= 4
                    && (cand_root == name_root
                        || cand_root.starts_with(&name_root)
                        || name_root.starts_with(&cand_root));
                if matches_file || matches_name {
                    let mtime = fs::metadata(path)
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    if best_cand
                        .as_ref()
                        .is_none_or(|(prev_time, _, _)| mtime > *prev_time)
                    {
                        best_cand = Some((mtime, path.clone(), fname.clone()));
                    }
                }
            }
            if let Some((_, path, fname)) = best_cand {
                matched = Some((path, fname));
            }
        }

        let Some((src_path, target_fname)) = matched else {
            result.remaining.push(item.clone());
            continue;
        };

        let kind = subdir_to_content_kind(&item.target_subdir)?;
        let safe_filename = sanitize_download_filename(&target_fname)?;
        let dest_dir = game_dir.join(kind.game_subdir());
        fs::create_dir_all(&dest_dir)?;
        let dest_path = dest_dir.join(&safe_filename);

        // Copy strictly read-only from Downloads (never move/delete original)
        let bytes = fs::read(&src_path)?;
        write_bytes_atomic(&dest_path, &bytes)?;

        let clean_meta_name = item
            .mod_name
            .split(" (версия заархивирована")
            .next()
            .unwrap_or(&item.mod_name)
            .trim()
            .to_string();
        let meta = InstalledModMeta {
            filename: safe_filename,
            name: if clean_meta_name.is_empty() {
                item.mod_name.clone()
            } else {
                clean_meta_name
            },
            source: ModSource::CurseForge,
            project_id: item.source_project_id.clone(),
            slug: None,
            version_id: item.source_file_id.clone(),
            version_number: None,
            installed_by_optimizer: false,
            icon_url: None,
            incompatible_ids: Vec::new(),
        };
        record_installed_content(mgr, instance_id, kind, meta)?;
        result.picked_up.push(item.clone());
    }

    Ok(result)
}

fn normalized_manual_prefix(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let no_ext = lower
        .strip_suffix(".disabled")
        .unwrap_or(&lower);
    let no_ext = no_ext
        .strip_suffix(".jar")
        .or_else(|| no_ext.strip_suffix(".zip"))
        .unwrap_or(no_ext);

    let bytes = no_ext.as_bytes();
    let mut cut = no_ext.len();
    for i in 1..bytes.len() {
        let ch = bytes[i];
        let is_sep = ch == b'-' || ch == b'_' || ch == b' ' || ch == b'+';
        if !is_sep {
            continue;
        }
        let next = bytes.get(i + 1).copied();
        let next2 = bytes.get(i + 2).copied();
        let starts_ver = match (next, next2) {
            (Some(c), _) if c.is_ascii_digit() => true,
            (Some(b'v' | b'r'), Some(c)) if c.is_ascii_digit() => true,
            (Some(b'm'), Some(b'c')) => true,
            _ => false,
        };
        if starts_ver {
            cut = i;
            break;
        }
    }

    let head = &no_ext[..cut];
    let mut out = String::with_capacity(head.len());
    for token in head.split(|c: char| !c.is_alphanumeric()) {
        if matches!(
            token,
            "" | "forge" | "neoforge" | "fabric" | "quilt" | "mc" | "mod" | "shaders" | "shader"
        ) {
            continue;
        }
        out.push_str(token);
    }
    out
}

// ---------------------------------------------------------------------------
// Modpack Inspection (Modrinth `.mrpack` & CurseForge `.zip`)
// ---------------------------------------------------------------------------

fn parse_mrpack_loader(deps: &HashMap<String, String>) -> Result<(String, ModLoader)> {
    if deps.contains_key("quilt-loader") {
        return Err(KosterError::UnsupportedLoader(
            "Модпаки на Quilt пока не поддерживаются — выберите версию для Fabric, NeoForge или Forge"
                .to_string(),
        ));
    }

    let mc_version = deps
        .get("minecraft")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            KosterError::ArchiveError(
                "В modrinth.index.json отсутствует версия Minecraft (dependencies.minecraft)"
                    .to_string(),
            )
        })?;

    let loader = if let Some(v) = deps.get("fabric-loader") {
        ModLoader::Fabric {
            version: v.trim().to_string(),
        }
    } else if let Some(v) = deps.get("neoforge") {
        ModLoader::NeoForge {
            version: v.trim().to_string(),
        }
    } else if let Some(v) = deps.get("forge") {
        ModLoader::Forge {
            version: v.trim().to_string(),
        }
    } else {
        ModLoader::Vanilla
    };

    Ok((mc_version, loader))
}

fn parse_cf_loader(loaders: &[CfManifestLoader]) -> Result<ModLoader> {
    let chosen = loaders
        .iter()
        .find(|l| l.primary)
        .or_else(|| loaders.first());

    let Some(entry) = chosen else {
        return Ok(ModLoader::Vanilla);
    };

    let raw = entry.id.trim();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("quilt-") {
        return Err(KosterError::UnsupportedLoader(
            "Модпаки на Quilt пока не поддерживаются — выберите версию для Fabric, NeoForge или Forge"
                .to_string(),
        ));
    }
    if let Some(ver) = strip_prefix_ci(raw, "fabric-") {
        Ok(ModLoader::Fabric {
            version: ver.to_string(),
        })
    } else if let Some(ver) = strip_prefix_ci(raw, "neoforge-") {
        Ok(ModLoader::NeoForge {
            version: ver.to_string(),
        })
    } else if let Some(ver) = strip_prefix_ci(raw, "forge-") {
        Ok(ModLoader::Forge {
            version: ver.to_string(),
        })
    } else {
        Ok(ModLoader::Vanilla)
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn read_zip_member_string(archive: &mut zip::ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

/// Inspects a local `.mrpack` or CurseForge `.zip` modpack archive and returns its metadata preview.
pub fn inspect_modpack_archive(archive_path: &Path) -> Result<ModpackPreview> {
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| KosterError::ArchiveError(format!("Не удалось открыть архив модпака: {err}")))?;

    if let Some(mr_json) = read_zip_member_string(&mut archive, "modrinth.index.json") {
        let index: MrpackIndex = serde_json::from_str(&mr_json)?;
        let (mc_version, loader) = parse_mrpack_loader(&index.dependencies)?;
        let client_files = index
            .files
            .iter()
            .filter(|f| {
                !f.env
                    .as_ref()
                    .and_then(|e| e.client.as_deref())
                    .is_some_and(|c| c.eq_ignore_ascii_case("unsupported"))
            })
            .count();

        return Ok(ModpackPreview {
            format: ModpackFormat::ModrinthMrpack,
            name: index.name.trim().to_string(),
            version_id: index.version_id,
            summary: index
                .summary
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            mc_version,
            loader,
            file_count: client_files,
        });
    }

    if let Some(cf_json) = read_zip_member_string(&mut archive, "manifest.json") {
        let manifest: CfManifest = serde_json::from_str(&cf_json)?;
        let mc_version = manifest.minecraft.version.trim().to_string();
        if mc_version.is_empty() {
            return Err(KosterError::ArchiveError(
                "В manifest.json отсутствует версия Minecraft".to_string(),
            ));
        }
        let loader = parse_cf_loader(&manifest.minecraft.mod_loaders)?;

        return Ok(ModpackPreview {
            format: ModpackFormat::CurseForgeZip,
            name: manifest.name.trim().to_string(),
            version_id: manifest.version,
            summary: None,
            mc_version,
            loader,
            file_count: manifest.files.len(),
        });
    }

    Err(KosterError::ArchiveError(
        "Архив не содержит modrinth.index.json или manifest.json и не является модпаком".to_string(),
    ))
}

fn emit_stage(tx: &Option<mpsc::Sender<ModpackInstallEvent>>, label: impl Into<String>, cur: u32, total: u32) {
    if let Some(sender) = tx {
        let _ = sender.try_send(ModpackInstallEvent::Stage {
            label: label.into(),
            current: cur,
            total,
        });
    }
}

/// Safely extracts entries matching any prefix in `override_prefixes` into `dest_dir`,
/// rejecting any path traversal (Zip Slip) across all override entries.
fn extract_overrides_safe(
    archive_path: &Path,
    dest_dir: &Path,
    override_prefixes: &[&str],
) -> Result<usize> {
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| KosterError::ArchiveError(format!("Не удалось открыть архив: {err}")))?;

    fs::create_dir_all(dest_dir)?;
    let mut extracted_count = 0_usize;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|err| {
            KosterError::ArchiveError(format!("Ошибка чтения записи ZIP #{idx}: {err}"))
        })?;
        let raw_name = entry
            .name()
            .map_err(|err| {
                KosterError::ArchiveError(format!("Ошибка имени записи ZIP #{idx}: {err}"))
            })?
            .into_owned();
        let normalized = raw_name.replace('\\', "/");

        if normalized.starts_with("__MACOSX/") {
            continue;
        }

        let Some(rest) = override_prefixes
            .iter()
            .find_map(|prefix| normalized.strip_prefix(prefix))
        else {
            continue;
        };

        // Strictly reject Zip Slip inside overrides (e.g. `overrides/../../evil.txt`)
        let rel_path = sanitize_archive_entry_path(rest)?;
        if rel_path.as_os_str().is_empty() {
            continue;
        }

        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() || normalized.ends_with('/') {
            fs::create_dir_all(&out_path)?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out_file = File::create(&out_path)?;
        io::copy(&mut entry, &mut out_file)?;
        extracted_count += 1;
    }

    Ok(extracted_count)
}

// ---------------------------------------------------------------------------
// Modrinth `.mrpack` Installer
// ---------------------------------------------------------------------------

/// Extracts `(project_id, version_id)` from a Modrinth CDN file URL such as:
/// `https://cdn.modrinth.com/data/<project_id>/versions/<version_id>/<filename>`
/// (also supports `cdn-raw.modrinth.com` and mirrors preserving `/data/<pid>/versions/<vid>/`).
pub fn parse_modrinth_cdn_url(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let after_scheme = without_query
        .strip_prefix("https://")
        .or_else(|| without_query.strip_prefix("http://"))?;
    let slash_idx = after_scheme.find('/')?;
    let path = &after_scheme[slash_idx..];

    let data_pos = path.find("/data/")?;
    let rest = &path[data_pos + "/data/".len()..];
    let mut parts = rest.split('/');
    let project_id = parts.next()?.trim();
    let versions_seg = parts.next()?.trim();
    let version_id = parts.next()?.trim();

    if !versions_seg.eq_ignore_ascii_case("versions") {
        return None;
    }
    let is_valid_id = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if !is_valid_id(project_id) || !is_valid_id(version_id) {
        return None;
    }

    Some((project_id.to_string(), version_id.to_string()))
}

fn content_kind_for_rel_path(rel_path: &Path) -> Option<(ContentKind, String)> {
    let comps: Vec<&str> = rel_path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    if comps.len() != 2 {
        return None;
    }
    let kind = match comps[0].to_ascii_lowercase().as_str() {
        "mods" => ContentKind::Mods,
        "resourcepacks" => ContentKind::ResourcePacks,
        "shaderpacks" => ContentKind::Shaders,
        _ => return None,
    };
    Some((kind, comps[1].to_string()))
}

fn is_loopback_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    low.starts_with("http://127.0.0.1")
        || low.starts_with("http://localhost")
        || low.starts_with("http://[::1]")
}

/// Installs a local Modrinth `.mrpack` archive into a brand-new Koster instance.
///
/// Cleans up the partially created instance on cancellation or fatal error.
#[allow(clippy::too_many_arguments)]
pub async fn install_mrpack_from_file(
    http: &HttpClient,
    config: &AppConfig,
    mgr: &InstanceManager,
    archive_path: &Path,
    custom_name: Option<&str>,
    cancel: Option<&LaunchCancelToken>,
    on_event: Option<mpsc::Sender<ModpackInstallEvent>>,
) -> Result<ModpackInstallOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }

    emit_stage(&on_event, "Чтение манифеста модпака (.mrpack)...", 0, 1);

    let archive_owned = archive_path.to_path_buf();
    let index: MrpackIndex = tokio::task::spawn_blocking(move || -> Result<MrpackIndex> {
        let file = File::open(&archive_owned)?;
        let mut archive = zip::ZipArchive::new(file).map_err(|err| {
            KosterError::ArchiveError(format!("Не удалось открыть .mrpack: {err}"))
        })?;
        let raw = read_zip_member_string(&mut archive, "modrinth.index.json").ok_or_else(|| {
            KosterError::ArchiveError("Архив не содержит modrinth.index.json".to_string())
        })?;
        Ok(serde_json::from_str(&raw)?)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let (mc_version, loader) = parse_mrpack_loader(&index.dependencies)?;

    // Filter to client-compatible files and validate ALL target paths BEFORE creating instance
    let mut download_jobs: Vec<(PathBuf, Vec<String>, Option<ExpectedHash>)> = Vec::new();
    for file in index.files {
        let is_client_unsupported = file
            .env
            .as_ref()
            .and_then(|e| e.client.as_deref())
            .is_some_and(|c| c.eq_ignore_ascii_case("unsupported"));
        if is_client_unsupported {
            continue;
        }
        let clean_rel = sanitize_archive_entry_path(&file.path)?;
        if clean_rel.as_os_str().is_empty() {
            continue;
        }
        let expected_hash = file
            .hashes
            .sha1
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ExpectedHash::sha1);
        let _ = file.hashes.sha512;
        download_jobs.push((clean_rel, file.downloads, expected_hash));
    }

    let final_name = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let n = index.name.trim();
            if n.is_empty() { "Modpack" } else { n }
        })
        .to_string();

    let instance = mgr.create_unique(&final_name, &mc_version, loader, None)?;
    let instance_id = instance.id.clone();

    let install_res: Result<ModpackInstallOutcome> = async {
        let game_dir = mgr.game_dir(&instance_id)?;
        let total_files = download_jobs.len() as u32;
        let completed = Arc::new(AtomicU32::new(0));
        let concurrency = config.max_concurrent_downloads.clamp(1, 16);
        let sem = Arc::new(Semaphore::new(concurrency));

        struct MrpackDownloadedEntry {
            rel_path: PathBuf,
            urls: Vec<String>,
            sha1: Option<String>,
        }

        enum MrpackJobOutcome {
            Downloaded(Box<MrpackDownloadedEntry>),
            FallbackManual(ManualDownloadItem),
        }

        let mut join_set: JoinSet<Result<MrpackJobOutcome>> = JoinSet::new();

        emit_stage(
            &on_event,
            format!("Скачивание файлов: 0 / {total_files}"),
            0,
            total_files.max(1),
        );

        for (rel_path, urls, expected_hash) in download_jobs {
            if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
                return Err(KosterError::Cancelled);
            }
            let permit = Arc::clone(&sem)
                .acquire_owned()
                .await
                .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))?;
            let http_c = http.clone();
            let dest_path = game_dir.join(&rel_path);
            let cancel_c = cancel.cloned();
            let done_c = Arc::clone(&completed);
            let tx_c = on_event.clone();

            join_set.spawn(async move {
                let _permit = permit;
                if cancel_c.as_ref().is_some_and(LaunchCancelToken::is_cancelled) {
                    return Err(KosterError::Cancelled);
                }

                let display_name = rel_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                let target_subdir = rel_path
                    .parent()
                    .and_then(|p| p.to_str())
                    .map(|s| s.replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "mods".to_string());

                let cur_done = done_c.load(Ordering::SeqCst);
                emit_stage(
                    &tx_c,
                    format!("Скачивание файлов: {cur_done} / {total_files} · {display_name}"),
                    cur_done,
                    total_files.max(1),
                );

                let fallback_item = ManualDownloadItem {
                    mod_name: display_name.clone(),
                    file_name: display_name.clone(),
                    target_subdir,
                    expected_sha1: expected_hash.as_ref().map(|h| h.hex.clone()),
                    website_url: urls.first().cloned().unwrap_or_default(),
                    source_project_id: None,
                    source_file_id: None,
                };

                if urls.is_empty() {
                    warn!(file = %rel_path.display(), "No download URLs in .mrpack entry; queuing for manual pickup");
                    let now_done = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                    emit_stage(
                        &tx_c,
                        format!("Скачивание файлов: {now_done} / {total_files} · {display_name}"),
                        now_done,
                        total_files.max(1),
                    );
                    return Ok(MrpackJobOutcome::FallbackManual(fallback_item));
                }

                let mut last_err: Option<KosterError> = None;
                for url in &urls {
                    if cancel_c.as_ref().is_some_and(LaunchCancelToken::is_cancelled) {
                        return Err(KosterError::Cancelled);
                    }
                    match http_c
                        .download_file_cancellable(
                            url,
                            &dest_path,
                            expected_hash.as_ref(),
                            None,
                            cancel_c.as_ref(),
                        )
                        .await
                    {
                        Ok(()) => {
                            last_err = None;
                            break;
                        }
                        Err(KosterError::Cancelled) => return Err(KosterError::Cancelled),
                        Err(err) => {
                            warn!(url = %url, error = %err, "Failed downloading .mrpack file from mirror; trying next URL");
                            last_err = Some(err);
                        }
                    }
                }

                let now_done = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                emit_stage(
                    &tx_c,
                    format!("Скачивание файлов: {now_done} / {total_files} · {display_name}"),
                    now_done,
                    total_files.max(1),
                );

                if let Some(err) = last_err {
                    warn!(
                        file = %display_name,
                        error = %err,
                        "All mirrors failed for .mrpack file; preserving instance and queuing for manual download"
                    );
                    return Ok(MrpackJobOutcome::FallbackManual(fallback_item));
                }

                Ok(MrpackJobOutcome::Downloaded(Box::new(MrpackDownloadedEntry {
                    rel_path,
                    urls,
                    sha1: expected_hash.map(|h| h.hex),
                })))
            });
        }

        let mut downloaded_files = 0_usize;
        let mut downloaded_entries: Vec<MrpackDownloadedEntry> = Vec::new();
        let mut pending_manual: Vec<ManualDownloadItem> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            match res {
                Ok(Ok(MrpackJobOutcome::Downloaded(entry))) => {
                    downloaded_files += 1;
                    downloaded_entries.push(*entry);
                }
                Ok(Ok(MrpackJobOutcome::FallbackManual(item))) => pending_manual.push(item),
                Ok(Err(err)) => {
                    join_set.abort_all();
                    return Err(err);
                }
                Err(join_err) => {
                    join_set.abort_all();
                    return Err(KosterError::Io(std::io::Error::other(join_err.to_string())));
                }
            }
        }

        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }

        if total_files > 0 && downloaded_files == 0 && pending_manual.is_empty() {
            return Err(KosterError::ArchiveError(
                "Не удалось скачать ни одного файла модпака .mrpack".to_string(),
            ));
        }

        // Persist Modrinth metadata sidecars (`mods_meta.json`, `resourcepacks_meta.json`,
        // `shaderpacks_meta.json`) so CatalogView immediately recognizes installed files.
        struct PendingMrpackMeta {
            kind: ContentKind,
            filename: String,
            project_id: Option<String>,
            version_id: Option<String>,
            version_number: Option<String>,
            sha1: Option<String>,
            all_loopback: bool,
        }

        let mut meta_items: Vec<PendingMrpackMeta> = Vec::new();
        let mut hashes_to_lookup: Vec<String> = Vec::new();

        for entry in &downloaded_entries {
            let Some((kind, filename)) = content_kind_for_rel_path(&entry.rel_path) else {
                continue;
            };
            let parsed_ids = entry.urls.iter().find_map(|u| parse_modrinth_cdn_url(u));
            let all_loopback = !entry.urls.is_empty() && entry.urls.iter().all(|u| is_loopback_url(u));
            let (project_id, version_id) = match parsed_ids {
                Some((pid, vid)) => (Some(pid), Some(vid)),
                None => {
                    if !all_loopback
                        && let Some(sha1) = entry.sha1.as_deref().map(str::trim).filter(|s| !s.is_empty())
                    {
                        hashes_to_lookup.push(sha1.to_ascii_lowercase());
                    }
                    (None, None)
                }
            };
            meta_items.push(PendingMrpackMeta {
                kind,
                filename,
                project_id,
                version_id,
                version_number: None,
                sha1: entry.sha1.as_deref().map(|s| s.trim().to_ascii_lowercase()),
                all_loopback,
            });
        }

        if !hashes_to_lookup.is_empty()
            && let Ok(hash_map) = lookup_modrinth_files_by_sha1(http, &hashes_to_lookup).await
        {
            for item in &mut meta_items {
                if item.project_id.is_none()
                    && let Some(sha1) = item.sha1.as_deref()
                    && let Some(found) = hash_map.get(sha1)
                {
                    item.project_id = Some(found.project_id.clone());
                    item.version_id = Some(found.version_id.clone());
                    if !found.version_number.trim().is_empty() {
                        item.version_number = Some(found.version_number.clone());
                    }
                }
            }
        }

        let project_ids_for_briefs: Vec<String> = meta_items
            .iter()
            .filter(|m| !m.all_loopback)
            .filter_map(|m| m.project_id.clone())
            .collect();
        let briefs = if project_ids_for_briefs.is_empty() {
            HashMap::new()
        } else {
            fetch_modrinth_projects_batch(http, &project_ids_for_briefs).await
        };

        let mut by_kind: HashMap<ContentKind, Vec<InstalledModMeta>> = HashMap::new();
        for item in meta_items {
            let Some(pid) = item.project_id else {
                continue;
            };
            let brief = briefs.get(&pid);
            let fallback_name = Path::new(&item.filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&item.filename)
                .to_string();
            let name = brief
                .map(|b| b.title.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback_name);
            let slug = brief
                .map(|b| b.slug.trim().to_string())
                .filter(|s| !s.is_empty());
            let icon_url = brief.and_then(|b| b.icon_url.clone());

            by_kind.entry(item.kind).or_default().push(InstalledModMeta {
                filename: item.filename,
                name,
                source: ModSource::Modrinth,
                project_id: Some(pid),
                slug,
                version_id: item.version_id,
                version_number: item.version_number,
                icon_url,
                installed_by_optimizer: false,
                incompatible_ids: Vec::new(),
            });
        }

        if !by_kind.is_empty() {
            let mgr_meta = mgr.clone();
            let inst_meta = instance_id.clone();
            let _ = tokio::task::spawn_blocking(move || {
                for (kind, metas) in by_kind {
                    if let Err(err) = record_installed_content_batch(&mgr_meta, &inst_meta, kind, metas) {
                        warn!(instance = %inst_meta, error = %err, "Failed recording .mrpack content metadata");
                    }
                }
            })
            .await;
        }

        emit_stage(
            &on_event,
            "Распаковка overrides и client-overrides...",
            total_files.max(1),
            total_files.max(1),
        );

        let arch_extract = archive_path.to_path_buf();
        let game_extract = game_dir.clone();
        let extracted_overrides = tokio::task::spawn_blocking(move || {
            extract_overrides_safe(
                &arch_extract,
                &game_extract,
                &["overrides/", "client-overrides/"],
            )
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        Ok(ModpackInstallOutcome {
            instance,
            downloaded_files,
            modrinth_fallback_files: 0,
            extracted_overrides,
            pending_manual,
        })
    }
    .await;

    if install_res.is_err() {
        warn!(instance = %instance_id, "Cleaning up incomplete .mrpack instance after failure/cancellation");
        let _ = mgr.delete(&instance_id);
    }

    install_res
}

// ---------------------------------------------------------------------------
// CurseForge `.zip` Modpack Installer (with Legal Modrinth SHA-1 Fallback)
// ---------------------------------------------------------------------------

/// Installs a local CurseForge `.zip` modpack archive into a brand-new Koster instance.
#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_pack_from_file(
    http: &HttpClient,
    api_key: &str,
    config: &AppConfig,
    mgr: &InstanceManager,
    archive_path: &Path,
    custom_name: Option<&str>,
    cancel: Option<&LaunchCancelToken>,
    on_event: Option<mpsc::Sender<ModpackInstallEvent>>,
) -> Result<ModpackInstallOutcome> {
    install_curseforge_pack_from_file_with_bases(
        http,
        CURSEFORGE_API_BASE,
        MODRINTH_API_BASE,
        api_key,
        config,
        mgr,
        archive_path,
        custom_name,
        cancel,
        on_event,
    )
    .await
}

/// Testable variant of [`install_curseforge_pack_from_file`] accepting custom CurseForge & Modrinth base URLs.
#[allow(clippy::too_many_arguments)]
pub async fn install_curseforge_pack_from_file_with_bases(
    http: &HttpClient,
    cf_base_url: &str,
    modrinth_base_url: &str,
    api_key: &str,
    config: &AppConfig,
    mgr: &InstanceManager,
    archive_path: &Path,
    custom_name: Option<&str>,
    cancel: Option<&LaunchCancelToken>,
    on_event: Option<mpsc::Sender<ModpackInstallEvent>>,
) -> Result<ModpackInstallOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }
    if api_key.trim().is_empty() {
        return Err(KosterError::ModApiKeyMissing(
            "Для установки модпака CurseForge укажите API-ключ в Настройках".to_string(),
        ));
    }

    emit_stage(&on_event, "Чтение manifest.json CurseForge...", 0, 1);

    let archive_owned = archive_path.to_path_buf();
    let manifest: CfManifest = tokio::task::spawn_blocking(move || -> Result<CfManifest> {
        let file = File::open(&archive_owned)?;
        let mut archive = zip::ZipArchive::new(file).map_err(|err| {
            KosterError::ArchiveError(format!("Не удалось открыть архив CurseForge: {err}"))
        })?;
        let raw = read_zip_member_string(&mut archive, "manifest.json").ok_or_else(|| {
            KosterError::ArchiveError("Архив не содержит manifest.json".to_string())
        })?;
        Ok(serde_json::from_str(&raw)?)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    let mc_version = manifest.minecraft.version.trim().to_string();
    if mc_version.is_empty() {
        return Err(KosterError::ArchiveError(
            "В manifest.json отсутствует версия Minecraft".to_string(),
        ));
    }
    let loader = parse_cf_loader(&manifest.minecraft.mod_loaders)?;

    let final_name = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let n = manifest.name.trim();
            if n.is_empty() { "Modpack" } else { n }
        })
        .to_string();

    let instance = mgr.create_unique(&final_name, &mc_version, loader, None)?;
    let instance_id = instance.id.clone();

    let install_res: Result<ModpackInstallOutcome> = async {
        let game_dir = mgr.game_dir(&instance_id)?;
        let active_entries: Vec<&CfManifestFile> =
            manifest.files.iter().filter(|f| f.required).collect();
        let file_ids: Vec<u64> = active_entries.iter().map(|f| f.file_id).collect();
        let mod_ids: Vec<u64> = active_entries.iter().map(|f| f.project_id).collect();

        emit_stage(
            &on_event,
            format!("Получение списка файлов CurseForge ({})...", file_ids.len()),
            0,
            file_ids.len().max(1) as u32,
        );

        let (cf_files, cf_mods) = tokio::try_join!(
            fetch_curseforge_files_batch_with_base(http, cf_base_url, api_key, &file_ids),
            fetch_curseforge_mods_batch_with_base(http, cf_base_url, api_key, &mod_ids),
        )?;

        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }

        // Batch-check ALL restricted files (`download_url == None`) against Modrinth official SHA-1 API
        let restricted_hashes: Vec<String> = cf_files
            .iter()
            .filter(|f| f.download_url.is_none())
            .filter_map(|f| f.sha1.clone())
            .collect();

        let modrinth_matches = if !restricted_hashes.is_empty() {
            emit_stage(
                &on_event,
                format!(
                    "Поиск альтернатив на Modrinth по SHA-1 ({})...",
                    restricted_hashes.len()
                ),
                0,
                cf_files.len().max(1) as u32,
            );
            match lookup_modrinth_files_by_sha1_with_base(
                http,
                modrinth_base_url,
                &restricted_hashes,
            )
            .await
            {
                Ok(map) => map,
                Err(err) => {
                    warn!(error = %err, "Modrinth SHA-1 fallback lookup failed; marking restricted files as manual");
                    HashMap::new()
                }
            }
        } else {
            HashMap::new()
        };

        struct CfDownloadJob {
            dest_path: PathBuf,
            url: String,
            expected_hash: Option<ExpectedHash>,
            kind: ContentKind,
            meta: InstalledModMeta,
            manual_item: ManualDownloadItem,
            used_modrinth_fallback: bool,
        }

        let mut download_jobs: Vec<CfDownloadJob> = Vec::new();
        let mut pending_manual: Vec<ManualDownloadItem> = Vec::new();

        for cf_file in cf_files {
            let summary = cf_mods.get(&cf_file.mod_id);
            let target_subdir = summary
                .map(|s| cf_class_id_to_subdir(s.class_id))
                .unwrap_or("mods");
            let kind = subdir_to_content_kind(target_subdir)?;
            let mod_name = summary
                .map(|s| s.name.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    if !cf_file.display_name.trim().is_empty() {
                        cf_file.display_name.clone()
                    } else {
                        format!("CurseForge #{}", cf_file.mod_id)
                    }
                });
            let website_base = summary.map(|s| s.website_url.as_str()).unwrap_or("");
            let is_archived = cf_file.is_archived();
            let file_page_url = if is_archived {
                curseforge_files_list_url(website_base, cf_file.mod_id)
            } else {
                curseforge_file_page_url(website_base, cf_file.mod_id, cf_file.id)
            };
            let manual_mod_name = if is_archived {
                format!("{mod_name} (версия заархивирована — скачайте актуальную для MC)")
            } else {
                mod_name.clone()
            };
            let manual_expected_sha1 = if is_archived {
                None
            } else {
                cf_file.sha1.clone()
            };

            struct ResolvedCfSource {
                url: String,
                source: ModSource,
                project_id: Option<String>,
                version_id: Option<String>,
                used_modrinth_fallback: bool,
            }

            let resolved = if let Some(url) = cf_file.download_url.clone() {
                Some(ResolvedCfSource {
                    url,
                    source: ModSource::CurseForge,
                    project_id: Some(cf_file.mod_id.to_string()),
                    version_id: Some(cf_file.id.to_string()),
                    used_modrinth_fallback: false,
                })
            } else if let Some(sha) = cf_file.sha1.as_deref()
                && let Some(mr_match) = modrinth_matches.get(sha)
            {
                Some(ResolvedCfSource {
                    url: mr_match.download_url.clone(),
                    source: ModSource::Modrinth,
                    project_id: Some(mr_match.project_id.clone()),
                    version_id: Some(mr_match.version_id.clone()),
                    used_modrinth_fallback: true,
                })
            } else {
                None
            };

            let Some(ResolvedCfSource {
                url,
                source,
                project_id,
                version_id,
                used_modrinth_fallback,
            }) = resolved
            else {
                pending_manual.push(ManualDownloadItem {
                    mod_name: manual_mod_name,
                    file_name: cf_file.file_name,
                    target_subdir: target_subdir.to_string(),
                    expected_sha1: manual_expected_sha1,
                    website_url: file_page_url,
                    source_project_id: Some(cf_file.mod_id.to_string()),
                    source_file_id: Some(cf_file.id.to_string()),
                });
                continue;
            };

            let safe_filename = sanitize_download_filename(&cf_file.file_name)?;
            let dest_path = game_dir.join(kind.game_subdir()).join(&safe_filename);
            let manual_item = ManualDownloadItem {
                mod_name: manual_mod_name,
                file_name: safe_filename.clone(),
                target_subdir: target_subdir.to_string(),
                expected_sha1: manual_expected_sha1,
                website_url: file_page_url,
                source_project_id: Some(cf_file.mod_id.to_string()),
                source_file_id: Some(cf_file.id.to_string()),
            };
            let meta = InstalledModMeta {
                filename: safe_filename,
                name: mod_name,
                source,
                project_id,
                slug: summary.map(|s| s.slug.clone()),
                version_id,
                version_number: Some(cf_file.display_name),
                installed_by_optimizer: false,
                icon_url: summary.and_then(|s| s.icon_url.clone()),
                incompatible_ids: Vec::new(),
            };

            download_jobs.push(CfDownloadJob {
                dest_path,
                url,
                expected_hash: cf_file.sha1.as_deref().map(ExpectedHash::sha1),
                kind,
                meta,
                manual_item,
                used_modrinth_fallback,
            });
        }

        let total_dl = download_jobs.len() as u32;
        let completed = Arc::new(AtomicU32::new(0));
        let concurrency = config.max_concurrent_downloads.clamp(1, 16);
        let sem = Arc::new(Semaphore::new(concurrency));

        enum CfJobOutcome {
            Downloaded {
                kind: ContentKind,
                meta: InstalledModMeta,
                used_modrinth_fallback: bool,
            },
            FallbackManual(ManualDownloadItem),
        }

        let mut join_set: JoinSet<Result<CfJobOutcome>> = JoinSet::new();

        emit_stage(
            &on_event,
            format!("Скачивание файлов: 0 / {total_dl}"),
            0,
            total_dl.max(1),
        );

        for job in download_jobs {
            if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
                return Err(KosterError::Cancelled);
            }
            let permit = Arc::clone(&sem)
                .acquire_owned()
                .await
                .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))?;
            let http_c = http.clone();
            let cancel_c = cancel.cloned();
            let done_c = Arc::clone(&completed);
            let tx_c = on_event.clone();

            join_set.spawn(async move {
                let _permit = permit;
                if cancel_c.as_ref().is_some_and(LaunchCancelToken::is_cancelled) {
                    return Err(KosterError::Cancelled);
                }

                let filename = job.meta.filename.clone();
                let cur_done = done_c.load(Ordering::SeqCst);
                emit_stage(
                    &tx_c,
                    format!("Скачивание файлов: {cur_done} / {total_dl} · {filename}"),
                    cur_done,
                    total_dl.max(1),
                );

                match http_c
                    .download_file_cancellable(
                        &job.url,
                        &job.dest_path,
                        job.expected_hash.as_ref(),
                        None,
                        cancel_c.as_ref(),
                    )
                    .await
                {
                    Ok(()) => {
                        let now_done = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                        emit_stage(
                            &tx_c,
                            format!("Скачивание файлов: {now_done} / {total_dl} · {filename}"),
                            now_done,
                            total_dl.max(1),
                        );
                        Ok(CfJobOutcome::Downloaded {
                            kind: job.kind,
                            meta: job.meta,
                            used_modrinth_fallback: job.used_modrinth_fallback,
                        })
                    }
                    Err(KosterError::Cancelled) => Err(KosterError::Cancelled),
                    Err(err) => {
                        warn!(
                            file = %filename,
                            url = %job.url,
                            error = %err,
                            "CurseForge modpack file download failed; preserving instance and queuing for manual pickup"
                        );
                        let now_done = done_c.fetch_add(1, Ordering::SeqCst) + 1;
                        emit_stage(
                            &tx_c,
                            format!("Скачивание файлов: {now_done} / {total_dl} · {filename}"),
                            now_done,
                            total_dl.max(1),
                        );
                        Ok(CfJobOutcome::FallbackManual(job.manual_item))
                    }
                }
            });
        }

        let mut recorded_metas: Vec<(ContentKind, InstalledModMeta)> = Vec::new();
        let mut modrinth_fallback_files = 0_usize;
        while let Some(res) = join_set.join_next().await {
            match res {
                Ok(Ok(CfJobOutcome::Downloaded {
                    kind,
                    meta,
                    used_modrinth_fallback,
                })) => {
                    if used_modrinth_fallback {
                        modrinth_fallback_files += 1;
                    }
                    recorded_metas.push((kind, meta));
                }
                Ok(Ok(CfJobOutcome::FallbackManual(item))) => {
                    pending_manual.push(item);
                }
                Ok(Err(err)) => {
                    join_set.abort_all();
                    return Err(err);
                }
                Err(join_err) => {
                    join_set.abort_all();
                    return Err(KosterError::Io(std::io::Error::other(join_err.to_string())));
                }
            }
        }

        if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
            return Err(KosterError::Cancelled);
        }

        let downloaded_files = recorded_metas.len();
        if total_dl > 0 && downloaded_files == 0 && pending_manual.is_empty() {
            return Err(KosterError::ArchiveError(
                "Не удалось скачать ни одного файла модпака CurseForge".to_string(),
            ));
        }

        // Persist metadata records cleanly in one blocking step
        let mgr_rec = mgr.clone();
        let inst_rec = instance_id.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            for (kind, meta) in recorded_metas {
                record_installed_content(&mgr_rec, &inst_rec, kind, meta)?;
            }
            Ok(())
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        let overrides_dir = manifest
            .overrides
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("overrides");
        let overrides_prefix = format!("{}/", overrides_dir.trim_end_matches('/'));

        emit_stage(
            &on_event,
            "Распаковка overrides модпака...",
            total_dl.max(1),
            total_dl.max(1),
        );

        let arch_extract = archive_path.to_path_buf();
        let game_extract = game_dir.clone();
        let extracted_overrides = tokio::task::spawn_blocking(move || {
            extract_overrides_safe(&arch_extract, &game_extract, &[overrides_prefix.as_str()])
        })
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

        info!(
            instance = %instance_id,
            downloaded = downloaded_files,
            modrinth_fallback = modrinth_fallback_files,
            manual = pending_manual.len(),
            "Installed CurseForge modpack"
        );

        Ok(ModpackInstallOutcome {
            instance,
            downloaded_files,
            modrinth_fallback_files,
            extracted_overrides,
            pending_manual,
        })
    }
    .await;

    if install_res.is_err() {
        warn!(instance = %instance_id, "Cleaning up incomplete CurseForge modpack instance after failure/cancellation");
        let _ = mgr.delete(&instance_id);
    }

    install_res
}

// ---------------------------------------------------------------------------
// Catalog Modpack Installer (Modrinth / CurseForge -> New Instance + Auto Icon)
// ---------------------------------------------------------------------------

/// Infers a supported image file extension from magic bytes (preferred) or URL path fallback.
pub fn infer_image_ext(url: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "jpg";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "webp";
    }
    if bytes.starts_with(b"GIF8") {
        return "gif";
    }
    let trimmed = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &bytes[i..])
        .unwrap_or(&[]);
    if trimmed.starts_with(b"<svg") || trimmed.starts_with(b"<?xml") {
        return "svg";
    }

    let path_part = url.split('?').next().unwrap_or(url);
    match lower_extension(path_part).as_deref() {
        Some("jpg" | "jpeg") => "jpg",
        Some("webp") => "webp",
        Some("gif") => "gif",
        Some("svg") => "svg",
        _ => "png",
    }
}

/// Scans a `.mrpack` or CurseForge `.zip` modpack archive for an embedded cover icon
/// (`icon.png`, `icon.webp`, `icon.jpg`, `icon.jpeg`, `pack.png`, `logo.png`) in the root
/// or `overrides/` / `client-overrides/` directory, respecting the 4 MiB icon size cap.
pub fn extract_modpack_archive_icon(archive_path: &Path) -> Option<(String, Vec<u8>)> {
    const ICON_NAMES: [&str; 8] = [
        "icon.png",
        "icon.webp",
        "icon.jpg",
        "icon.jpeg",
        "pack.png",
        "logo.png",
        "logo.webp",
        "logo.jpg",
    ];

    let file = File::open(archive_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;

    let mut best: Option<((usize, usize), usize, String)> = None;

    for idx in 0..archive.len() {
        let Ok(entry) = archive.by_index(idx) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let declared_size = entry.size();
        if declared_size == 0 || declared_size > MAX_ICON_BYTES as u64 {
            continue;
        }
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let Ok(clean) = sanitize_archive_entry_path(&raw_name) else {
            continue;
        };
        let parts: Vec<String> = clean
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_ascii_lowercase()))
            .collect();

        let (dir_rank, file_name) = match parts.as_slice() {
            [name] => (0usize, name.as_str()),
            [dir, name] if dir == "overrides" || dir == "client-overrides" => (1usize, name.as_str()),
            _ => continue,
        };

        let Some(name_rank) = ICON_NAMES.iter().position(|cand| *cand == file_name) else {
            continue;
        };

        let key = (dir_rank, name_rank);
        if best.as_ref().is_none_or(|(prev_key, _, _)| key < *prev_key) {
            best = Some((key, idx, file_name.to_string()));
        }
    }

    let (_, best_idx, best_name) = best?;
    let entry = archive.by_index(best_idx).ok()?;
    let mut bytes = Vec::new();
    entry
        .take((MAX_ICON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        return None;
    }

    let ext = infer_image_ext(&best_name, &bytes);
    Some((ext.to_string(), bytes))
}

/// Downloads a cover image from `icon_url` (using the shared image cache) and attaches it
/// as the instance's `icon_file`. Non-fatal: returns `None` on network or format errors.
pub async fn attach_modpack_icon_from_url(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    icon_url: &str,
) -> Option<InstanceConfig> {
    let url = icon_url.trim();
    if url.is_empty() {
        return None;
    }
    let bytes = match fetch_cached_image_bytes(http, mgr.paths(), url, MAX_ICON_BYTES).await {
        Ok(b) => b,
        Err(err) => {
            warn!(instance = instance_id, url = url, error = %err, "Failed to download modpack cover icon");
            return None;
        }
    };
    let ext = infer_image_ext(url, &bytes);
    let mgr_icon = mgr.clone();
    let inst_id = instance_id.to_string();
    match tokio::task::spawn_blocking(move || mgr_icon.set_instance_icon_bytes(&inst_id, ext, &bytes))
        .await
    {
        Ok(Ok(updated)) => Some(updated),
        Ok(Err(err)) => {
            warn!(instance = instance_id, error = %err, "Failed to persist modpack cover icon");
            None
        }
        Err(err) => {
            warn!(instance = instance_id, error = %err, "Cover icon blocking task failed");
            None
        }
    }
}

/// Extracts an embedded icon from a local modpack archive and attaches it to the instance.
pub async fn attach_modpack_icon_from_archive(
    mgr: &InstanceManager,
    instance_id: &str,
    archive_path: &Path,
) -> Option<InstanceConfig> {
    let mgr_icon = mgr.clone();
    let inst_id = instance_id.to_string();
    let path = archive_path.to_path_buf();
    match tokio::task::spawn_blocking(move || {
        let (ext, bytes) = extract_modpack_archive_icon(&path)?;
        mgr_icon.set_instance_icon_bytes(&inst_id, &ext, &bytes).ok()
    })
    .await
    {
        Ok(res) => res,
        Err(err) => {
            warn!(instance = instance_id, error = %err, "Archive icon extraction task failed");
            None
        }
    }
}

fn normalize_pack_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Strips trailing bracketed tags (`[NeoForge]`, `(2)`) and Minecraft/pack version numbers
/// from an instance name so catalog search finds the base modpack cleanly.
fn clean_pack_search_query(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for (open, close) in [('[', ']'), ('(', ')')] {
        while let Some(start) = s.find(open) {
            if let Some(rel_end) = s[start + 1..].find(close) {
                let end = start + 1 + rel_end + 1;
                s.replace_range(start..end, " ");
            } else {
                break;
            }
        }
    }

    let mut tokens: Vec<&str> = s.split_whitespace().collect();
    while let Some(last) = tokens.last().copied() {
        let lower = last.to_ascii_lowercase();
        let trimmed = lower.trim_start_matches('v');
        let looks_like_ver = !trimmed.is_empty()
            && trimmed.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-')
            && (trimmed.contains('.') || tokens.len() > 1 && trimmed.len() <= 2);
        let is_loader_tag = matches!(
            lower.as_str(),
            "fabric" | "forge" | "neoforge" | "quilt" | "vanilla" | "modpack"
        );
        if (looks_like_ver || is_loader_tag) && tokens.len() > 1 {
            tokens.pop();
        } else {
            break;
        }
    }

    let cleaned = tokens.join(" ");
    if cleaned.trim().is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    }
}

fn score_cover_hit(hit: &ModSearchHit, raw_name: &str, clean_name: &str, strict_match: bool) -> u32 {
    let hit_title = hit.title.trim();
    let raw_trimmed = raw_name.trim();
    if hit_title.is_empty() || raw_trimmed.is_empty() {
        return 0;
    }

    if hit_title.eq_ignore_ascii_case(raw_trimmed)
        || hit_title.to_lowercase() == raw_trimmed.to_lowercase()
    {
        return 1000;
    }

    let norm_hit = normalize_pack_title(hit_title);
    let norm_raw = normalize_pack_title(raw_trimmed);
    let norm_clean = normalize_pack_title(clean_name);
    if norm_hit.is_empty() || norm_raw.is_empty() {
        return 0;
    }

    if norm_hit == norm_raw || norm_hit == norm_clean {
        return 920;
    }

    let slug_norm = normalize_pack_title(&hit.slug);
    if !slug_norm.is_empty() && (slug_norm == norm_raw || slug_norm == norm_clean) {
        return 880;
    }

    if strict_match {
        // Allow exact base-name prefix when the user's instance name appends a version/tag
        // (e.g. "NightfallCraft 1.20.1" matching "NightfallCraft").
        if norm_hit.len() >= 4
            && (norm_raw.starts_with(&format!("{norm_hit} "))
                || norm_clean.starts_with(&format!("{norm_hit} ")))
        {
            return 780;
        }
        return 0;
    }

    // Relaxed mode (user explicitly clicked "Найти обложку"):
    // allow strong prefix, substring, or multi-word overlap, but never blind unrelated hits.
    if norm_hit.len() >= 4
        && (norm_raw.starts_with(&format!("{norm_hit} "))
            || norm_hit.starts_with(&format!("{norm_clean} ")))
    {
        return 760;
    }

    if norm_clean.len() >= 4 && (norm_hit.contains(&norm_clean) || norm_clean.contains(&norm_hit)) {
        return 640;
    }

    let q_tokens: Vec<&str> = norm_clean.split_whitespace().filter(|t| t.len() >= 2).collect();
    let h_tokens: Vec<&str> = norm_hit.split_whitespace().filter(|t| t.len() >= 2).collect();
    if !q_tokens.is_empty() && !h_tokens.is_empty() {
        let matched = q_tokens.iter().filter(|t| h_tokens.contains(t)).count();
        if matched > 0 {
            let ratio_pct = (matched * 100) / q_tokens.len().max(h_tokens.len());
            if matched == q_tokens.len() || ratio_pct >= 50 {
                return 400 + (ratio_pct as u32);
            }
        }
    }

    0
}

/// Searches Modrinth Modpacks and CurseForge Modpacks (when an API key is available)
/// by `name`, selects the best matching cover `icon_url`, downloads and attaches it
/// to `instance_id`.
///
/// When `strict_match` is `true` (used as automatic fallback after local archive install),
/// only exact / base-title matches are accepted. When `false` (explicit user click on
/// «Найти обложку»), strong substring and token-overlap matches are also accepted.
pub async fn find_and_attach_modpack_cover_by_name(
    http: &HttpClient,
    config: &AppConfig,
    mgr: &InstanceManager,
    instance_id: &str,
    name: &str,
    strict_match: bool,
) -> Option<InstanceConfig> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let clean_query = clean_pack_search_query(trimmed);
    let cf_key = resolve_curseforge_api_key(config);

    let mr_fut = search_modrinth(
        http,
        &clean_query,
        "",
        &ModLoader::Vanilla,
        ContentKind::Modpacks,
        CatalogSort::Relevance,
        CatalogCategory::All,
        8,
        0,
    );
    let cf_fut = async {
        match cf_key.as_deref() {
            Some(key) => search_curseforge(
                http,
                key,
                &clean_query,
                "",
                &ModLoader::Vanilla,
                ContentKind::Modpacks,
                CatalogSort::Relevance,
                CatalogCategory::All,
                8,
                0,
            )
            .await
            .ok(),
            None => None,
        }
    };

    let (mr_res, cf_res) = tokio::join!(mr_fut, cf_fut);

    let mut candidates: Vec<(u32, u64, String)> = Vec::new();
    for hit in mr_res
        .ok()
        .into_iter()
        .flat_map(|p| p.hits)
        .chain(cf_res.into_iter().flat_map(|p| p.hits))
    {
        let Some(url) = hit.icon_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) else {
            continue;
        };
        let score = score_cover_hit(&hit, trimmed, &clean_query, strict_match);
        if score > 0 {
            candidates.push((score, hit.downloads, url.to_string()));
        }
    }

    // Highest match score first, then most popular pack as tie-breaker.
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    for (_, _, url) in candidates.into_iter().take(3) {
        if let Some(updated) = attach_modpack_icon_from_url(http, mgr, instance_id, &url).await {
            return Some(updated);
        }
    }

    None
}

/// Downloads a modpack from the Modrinth or CurseForge catalog into a temporary cache archive,
/// installs it as a brand-new Koster instance, cleans up the temp archive, and applies the
/// modpack's cover icon automatically when available.
#[allow(clippy::too_many_arguments)]
pub async fn install_modpack_from_catalog(
    http: &HttpClient,
    config: &AppConfig,
    mgr: &InstanceManager,
    source: ModSource,
    project_id: &str,
    specific_version_id: Option<&str>,
    title: &str,
    icon_url: Option<&str>,
    website_url: &str,
    mc_version_filter: &str,
    loader_filter: &ModLoader,
    custom_name: Option<&str>,
    cancel: Option<&LaunchCancelToken>,
    on_event: Option<mpsc::Sender<ModpackInstallEvent>>,
) -> Result<ModpackInstallOutcome> {
    if cancel.is_some_and(LaunchCancelToken::is_cancelled) {
        return Err(KosterError::Cancelled);
    }

    emit_stage(&on_event, format!("Поиск версии модпака «{title}»..."), 0, 1);

    let (download_url, file_name, expected_sha1) = match source {
        ModSource::Modrinth => {
            let mut versions = fetch_modrinth_project_versions(
                http,
                project_id,
                mc_version_filter,
                loader_filter,
                ContentKind::Modpacks,
                specific_version_id.is_some(),
            )
            .await?;

            if versions.is_empty() && specific_version_id.is_none() {
                versions = fetch_modrinth_project_versions(
                    http,
                    project_id,
                    "",
                    &ModLoader::Vanilla,
                    ContentKind::Modpacks,
                    true,
                )
                .await?;
            }

            let chosen = if let Some(vid) = specific_version_id {
                versions.into_iter().find(|v| v.version_id == vid)
            } else {
                versions
                    .iter()
                    .find(|v| v.channel == VersionChannel::Release)
                    .or_else(|| versions.first())
                    .cloned()
            }
            .ok_or_else(|| {
                KosterError::ModNotCompatible(format!(
                    "Не найдена подходящая версия модпака «{title}» на Modrinth"
                ))
            })?;

            let url = chosen.download_url.ok_or_else(|| {
                KosterError::ArchiveError(format!(
                    "У версии «{}» отсутствует URL загрузки .mrpack",
                    chosen.name
                ))
            })?;
            (url, chosen.file_name, chosen.sha1)
        }
        ModSource::CurseForge => {
            let api_key = resolve_curseforge_api_key(config).ok_or_else(|| {
                KosterError::ModApiKeyMissing(
                    "Для установки модпака CurseForge укажите API-ключ в Настройках".to_string(),
                )
            })?;
            let mod_id = project_id.parse::<u64>().map_err(|_| {
                KosterError::InvalidConfig(format!("Некорректный ID CurseForge: {project_id}"))
            })?;

            let mut versions = fetch_curseforge_project_versions(
                http,
                &api_key,
                mod_id,
                mc_version_filter,
                loader_filter,
                ContentKind::Modpacks,
                specific_version_id.is_some(),
            )
            .await?;

            if versions.is_empty() && specific_version_id.is_none() {
                versions = fetch_curseforge_project_versions(
                    http,
                    &api_key,
                    mod_id,
                    "",
                    &ModLoader::Vanilla,
                    ContentKind::Modpacks,
                    true,
                )
                .await?;
            }

            let chosen = if let Some(vid) = specific_version_id {
                versions.into_iter().find(|v| v.version_id == vid)
            } else {
                versions
                    .iter()
                    .find(|v| v.channel == VersionChannel::Release)
                    .or_else(|| versions.first())
                    .cloned()
            }
            .ok_or_else(|| {
                KosterError::ModNotCompatible(format!(
                    "Не найдена подходящая версия модпака «{title}» на CurseForge"
                ))
            })?;

            let file_id = chosen.version_id.parse::<u64>().unwrap_or(0);
            let url = chosen.download_url.ok_or_else(|| {
                KosterError::ModDistributionRestricted {
                    mod_name: title.to_string(),
                    website_url: curseforge_file_page_url(website_url, mod_id, file_id),
                }
            })?;
            (url, chosen.file_name, chosen.sha1)
        }
        ModSource::Local => {
            return Err(KosterError::InvalidConfig(
                "Нельзя установить локальный источник из каталога".to_string(),
            ));
        }
    };

    let safe_name = sanitize_download_filename(&file_name)?;
    let temp_dir = mgr.paths().cache_dir().join("modpacks");
    tokio::fs::create_dir_all(&temp_dir).await?;
    let archive_path = temp_dir.join(format!("{}-{safe_name}", Uuid::new_v4()));

    emit_stage(
        &on_event,
        format!("Загрузка архива модпака «{title}»..."),
        0,
        1,
    );

    let expected_hash = expected_sha1.as_deref().map(ExpectedHash::sha1);
    let dl_res = http
        .download_file_cancellable(&download_url, &archive_path, expected_hash.as_ref(), None, cancel)
        .await;
    if let Err(err) = dl_res {
        let _ = tokio::fs::remove_file(&archive_path).await;
        return Err(err);
    }

    let name_override = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let t = title.trim();
            if t.is_empty() { None } else { Some(t) }
        });

    let install_res = match source {
        ModSource::Modrinth => {
            install_mrpack_from_file(
                http,
                config,
                mgr,
                &archive_path,
                name_override,
                cancel,
                on_event.clone(),
            )
            .await
        }
        ModSource::CurseForge => {
            let api_key = resolve_curseforge_api_key(config).ok_or_else(|| {
                KosterError::ModApiKeyMissing(
                    "Для установки модпака CurseForge укажите API-ключ в Настройках".to_string(),
                )
            })?;
            install_curseforge_pack_from_file(
                http,
                &api_key,
                config,
                mgr,
                &archive_path,
                name_override,
                cancel,
                on_event.clone(),
            )
            .await
        }
        ModSource::Local => unreachable!(),
    };

    let outcome_res = install_res;
    let mut outcome = match outcome_res {
        Ok(out) => out,
        Err(err) => {
            let _ = tokio::fs::remove_file(&archive_path).await;
            return Err(err);
        }
    };

    // Resolve cover icon URL: use passed icon_url, or lazily fetch from project metadata if absent.
    let mut resolved_icon_url = icon_url
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(str::to_string);

    if resolved_icon_url.is_none() {
        resolved_icon_url = match source {
            ModSource::Modrinth => {
                fetch_modrinth_project_details(http, project_id, None, ContentKind::Modpacks)
                    .await
                    .ok()
                    .and_then(|d| d.icon_url)
                    .map(|u| u.trim().to_string())
                    .filter(|u| !u.is_empty())
            }
            ModSource::CurseForge => {
                if let (Some(api_key), Ok(mod_id)) = (
                    resolve_curseforge_api_key(config),
                    project_id.parse::<u64>(),
                ) {
                    fetch_curseforge_mods_batch(http, &api_key, &[mod_id])
                        .await
                        .ok()
                        .and_then(|map| map.get(&mod_id).and_then(|m| m.icon_url.clone()))
                        .map(|u| u.trim().to_string())
                        .filter(|u| !u.is_empty())
                } else {
                    None
                }
            }
            ModSource::Local => None,
        };
    }

    // 1. Attach cover icon from catalog URL
    if let Some(url) = resolved_icon_url.as_deref()
        && let Some(updated) =
            attach_modpack_icon_from_url(http, mgr, &outcome.instance.id, url).await
    {
        outcome.instance = updated;
    }

    // 2. Fallback: extract embedded icon.png / pack.png from archive BEFORE deleting it
    if outcome.instance.icon_file.is_none()
        && let Some(updated) =
            attach_modpack_icon_from_archive(mgr, &outcome.instance.id, &archive_path).await
    {
        outcome.instance = updated;
    }

    let _ = tokio::fs::remove_file(&archive_path).await;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    use sha1::{Digest, Sha1};
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;

    use crate::config::{MirrorConfig, ProxyConfig};
    use crate::mods::local::list_installed_mods;
    use crate::paths::KosterPaths;

    fn write_zip_entries(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[tokio::test]
    async fn mrpack_install_and_zip_slip_rejection() {
        let client_jar = b"mrpack-client-mod-bytes";
        let client_sha1 = hex::encode(Sha1::digest(client_jar));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let jar_srv = client_jar.to_vec();
        let server = std::thread::spawn(move || {
            loop {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("HEAD ") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    let _ = stream.flush();
                    continue;
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/java-archive\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    jar_srv.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&jar_srv);
                let _ = stream.flush();
                break;
            }
        });

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().join("koster"));
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let cfg = AppConfig::default();

        // 1. Valid .mrpack with client mod, server-only mod (skipped), overrides, client-overrides, server-overrides (skipped)
        let valid_mrpack = tmp.path().join("pack.mrpack");
        let index_json = serde_json::json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0.0",
            "name": "Koster Fabric Pack",
            "summary": "Fast pack",
            "dependencies": {
                "minecraft": "1.21.4",
                "fabric-loader": "0.16.10"
            },
            "files": [
                {
                    "path": "mods/sodium-client.jar",
                    "hashes": { "sha1": client_sha1 },
                    "env": { "client": "required", "server": "unsupported" },
                    "downloads": [format!("{base}/sodium-client.jar")]
                },
                {
                    "path": "mods/server-only.jar",
                    "hashes": { "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" },
                    "env": { "client": "unsupported", "server": "required" },
                    "downloads": [format!("{base}/never-called.jar")]
                }
            ]
        })
        .to_string();

        write_zip_entries(
            &valid_mrpack,
            &[
                ("modrinth.index.json", index_json.as_bytes()),
                ("overrides/config/demo.toml", b"enabled = true\n"),
                ("client-overrides/options.txt", b"fov:0.5\n"),
                ("server-overrides/server.properties", b"motd=skip\n"),
            ],
        );

        let preview = inspect_modpack_archive(&valid_mrpack).unwrap();
        assert_eq!(preview.format, ModpackFormat::ModrinthMrpack);
        assert_eq!(preview.mc_version, "1.21.4");
        assert_eq!(
            preview.loader,
            ModLoader::Fabric {
                version: "0.16.10".to_string()
            }
        );
        assert_eq!(preview.file_count, 1);

        let outcome = install_mrpack_from_file(&http, &cfg, &mgr, &valid_mrpack, None, None, None)
            .await
            .unwrap();
        assert_eq!(outcome.downloaded_files, 1);
        assert_eq!(outcome.extracted_overrides, 2);

        let game_dir = mgr.game_dir(&outcome.instance.id).unwrap();
        assert_eq!(
            fs::read(game_dir.join("mods/sodium-client.jar")).unwrap(),
            client_jar
        );
        assert!(!game_dir.join("mods/server-only.jar").exists());
        assert_eq!(
            fs::read_to_string(game_dir.join("config/demo.toml")).unwrap(),
            "enabled = true\n"
        );
        assert_eq!(
            fs::read_to_string(game_dir.join("options.txt")).unwrap(),
            "fov:0.5\n"
        );
        assert!(!game_dir.join("server.properties").exists());

        // 2. Zip Slip in file.path must be rejected
        let slip_file_mrpack = tmp.path().join("slip-file.mrpack");
        let bad_index = serde_json::json!({
            "name": "EvilPack",
            "dependencies": { "minecraft": "1.21.4" },
            "files": [{
                "path": "../../evil.jar",
                "hashes": { "sha1": client_sha1 },
                "downloads": [format!("{base}/evil.jar")]
            }]
        })
        .to_string();
        write_zip_entries(&slip_file_mrpack, &[("modrinth.index.json", bad_index.as_bytes())]);
        assert!(
            install_mrpack_from_file(&http, &cfg, &mgr, &slip_file_mrpack, None, None, None)
                .await
                .is_err()
        );

        // 3. Zip Slip inside overrides/ must be rejected AND incomplete instance cleaned up
        let slip_ov_mrpack = tmp.path().join("slip-ov.mrpack");
        let clean_index = serde_json::json!({
            "name": "EvilOverrides",
            "dependencies": { "minecraft": "1.21.4" },
            "files": []
        })
        .to_string();
        write_zip_entries(
            &slip_ov_mrpack,
            &[
                ("modrinth.index.json", clean_index.as_bytes()),
                ("overrides/../../escape.txt", b"boom"),
            ],
        );
        let before_count = mgr.list().unwrap().len();
        assert!(
            install_mrpack_from_file(&http, &cfg, &mgr, &slip_ov_mrpack, None, None, None)
                .await
                .is_err()
        );
        assert_eq!(
            mgr.list().unwrap().len(),
            before_count,
            "Failed .mrpack install must clean up incomplete instance"
        );

        server.join().unwrap();
    }

    #[tokio::test]
    async fn curseforge_pack_install_modrinth_sha1_fallback_and_manual_pickup() {
        let cf_ok_bytes = b"cf-direct-mod-1";
        let cf_ok_sha1 = hex::encode(Sha1::digest(cf_ok_bytes));

        let mr_fb_bytes = b"modrinth-fallback-mod-2";
        let mr_fb_sha1 = hex::encode(Sha1::digest(mr_fb_bytes));

        let manual_bytes = b"manual-only-mod-3";
        let manual_sha1 = hex::encode(Sha1::digest(manual_bytes));

        // Mock CurseForge server
        let cf_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cf_addr = cf_listener.local_addr().unwrap();
        let cf_base = format!("http://{cf_addr}");
        let cf_base_srv = cf_base.clone();
        let cf_ok_srv = cf_ok_bytes.to_vec();
        let cf_ok_sha_srv = cf_ok_sha1.clone();
        let mr_fb_sha_srv = mr_fb_sha1.clone();
        let manual_sha_srv = manual_sha1.clone();

        let cf_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cf_stop_srv = Arc::clone(&cf_stop);
        cf_listener.set_nonblocking(true).unwrap();

        let cf_server = std::thread::spawn(move || {
            while !cf_stop_srv.load(Ordering::SeqCst) {
                match cf_listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0_u8; 8192];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first = req.lines().next().unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("/");

                        let (ctype, body): (&str, Vec<u8>) = if path == "/v1/mods/files" {
                            let json = serde_json::json!({
                                "data": [
                                    {
                                        "id": 1001,
                                        "modId": 101,
                                        "displayName": "Direct Mod",
                                        "fileName": "direct-mod-1.0.jar",
                                        "downloadUrl": format!("{cf_base_srv}/dl/direct-mod-1.0.jar"),
                                        "hashes": [{ "value": cf_ok_sha_srv, "algo": 1 }]
                                    },
                                    {
                                        "id": 2002,
                                        "modId": 202,
                                        "displayName": "Closed But On Modrinth",
                                        "fileName": "fallback-mod-2.0.jar",
                                        "downloadUrl": null,
                                        "hashes": [{ "value": mr_fb_sha_srv, "algo": 1 }]
                                    },
                                    {
                                        "id": 3003,
                                        "modId": 303,
                                        "displayName": "Strict Closed Mod",
                                        "fileName": "restricted-mod.jar",
                                        "downloadUrl": null,
                                        "hashes": [{ "value": manual_sha_srv, "algo": 1 }]
                                    }
                                ]
                            })
                            .to_string();
                            ("application/json", json.into_bytes())
                        } else if path == "/v1/mods" {
                            let json = serde_json::json!({
                                "data": [
                                    {
                                        "id": 101,
                                        "classId": 6,
                                        "slug": "direct-mod",
                                        "name": "Direct Mod",
                                        "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/direct-mod" }
                                    },
                                    {
                                        "id": 202,
                                        "classId": 6,
                                        "slug": "fallback-mod",
                                        "name": "Fallback Mod",
                                        "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/fallback-mod" }
                                    },
                                    {
                                        "id": 303,
                                        "classId": 6,
                                        "slug": "restricted-mod",
                                        "name": "Restricted Mod",
                                        "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/restricted-mod" }
                                    }
                                ]
                            })
                            .to_string();
                            ("application/json", json.into_bytes())
                        } else if path == "/dl/direct-mod-1.0.jar" {
                            ("application/java-archive", cf_ok_srv.clone())
                        } else {
                            ("application/json", b"{}".to_vec())
                        };

                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        // Mock Modrinth server (resolves mod 2 by exact SHA-1, returns nothing for mod 3)
        let mr_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mr_addr = mr_listener.local_addr().unwrap();
        let mr_base = format!("http://{mr_addr}");
        let mr_base_srv = mr_base.clone();
        let mr_fb_srv = mr_fb_bytes.to_vec();
        let mr_sha_srv = mr_fb_sha1.clone();

        let mr_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mr_stop_srv = Arc::clone(&mr_stop);
        mr_listener.set_nonblocking(true).unwrap();

        let mr_server = std::thread::spawn(move || {
            while !mr_stop_srv.load(Ordering::SeqCst) {
                match mr_listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0_u8; 8192];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");

                        let (ctype, body): (&str, Vec<u8>) = if path == "/v2/version_files" {
                            let json = serde_json::json!({
                                mr_sha_srv.clone(): {
                                    "id": "mr_ver_2",
                                    "project_id": "MR_PROJ_2",
                                    "name": "Fallback 2.0",
                                    "version_number": "2.0",
                                    "version_type": "release",
                                    "date_published": "2026-01-01T00:00:00Z",
                                    "files": [{
                                        "url": format!("{mr_base_srv}/cdn/fallback-mod-2.0.jar"),
                                        "filename": "fallback-mod-2.0.jar",
                                        "primary": true,
                                        "hashes": { "sha1": mr_sha_srv.clone() }
                                    }],
                                    "dependencies": []
                                }
                            })
                            .to_string();
                            ("application/json", json.into_bytes())
                        } else if path == "/cdn/fallback-mod-2.0.jar" {
                            ("application/java-archive", mr_fb_srv.clone())
                        } else {
                            ("application/json", b"{}".to_vec())
                        };

                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().join("koster"));
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let cfg = AppConfig::default();

        let cf_zip = tmp.path().join("cf-pack.zip");
        let manifest_json = serde_json::json!({
            "name": "CF Hybrid Pack",
            "version": "1.2",
            "minecraft": {
                "version": "1.21.1",
                "modLoaders": [{ "id": "neoforge-21.1.72", "primary": true }]
            },
            "overrides": "overrides",
            "files": [
                { "projectID": 101, "fileID": 1001, "required": true },
                { "projectID": 202, "fileID": 2002, "required": true },
                { "projectID": 303, "fileID": 3003, "required": true }
            ]
        })
        .to_string();
        write_zip_entries(
            &cf_zip,
            &[
                ("manifest.json", manifest_json.as_bytes()),
                ("overrides/config/pack.txt", b"ok"),
            ],
        );

        let outcome = install_curseforge_pack_from_file_with_bases(
            &http,
            &cf_base,
            &mr_base,
            "fake-key",
            &cfg,
            &mgr,
            &cf_zip,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        assert_eq!(outcome.instance.mc_version, "1.21.1");
        assert_eq!(
            outcome.instance.loader,
            ModLoader::NeoForge {
                version: "21.1.72".to_string()
            }
        );
        assert_eq!(outcome.downloaded_files, 2);
        assert_eq!(outcome.modrinth_fallback_files, 1);
        assert_eq!(outcome.extracted_overrides, 1);
        assert_eq!(outcome.pending_manual.len(), 1);
        assert_eq!(outcome.pending_manual[0].file_name, "restricted-mod.jar");
        assert_eq!(
            outcome.pending_manual[0].website_url,
            "https://www.curseforge.com/minecraft/mc-mods/restricted-mod/files/3003"
        );

        let game_dir = mgr.game_dir(&outcome.instance.id).unwrap();
        assert_eq!(
            fs::read(game_dir.join("mods/direct-mod-1.0.jar")).unwrap(),
            cf_ok_bytes
        );
        assert_eq!(
            fs::read(game_dir.join("mods/fallback-mod-2.0.jar")).unwrap(),
            mr_fb_bytes
        );

        // Simulate user downloading restricted-mod via browser as `restricted-mod (1).jar`
        let fake_downloads = tmp.path().join("Downloads");
        fs::create_dir_all(&fake_downloads).unwrap();
        let renamed_in_dl = fake_downloads.join("restricted-mod (1).jar");
        fs::write(&renamed_in_dl, manual_bytes).unwrap();

        let pickup = scan_and_pickup_manual_downloads(
            &mgr,
            &outcome.instance.id,
            &outcome.pending_manual,
            &[fake_downloads],
        )
        .unwrap();

        assert_eq!(pickup.picked_up.len(), 1);
        assert!(pickup.remaining.is_empty());
        assert_eq!(
            fs::read(game_dir.join("mods/restricted-mod.jar")).unwrap(),
            manual_bytes
        );
        assert!(
            renamed_in_dl.is_file(),
            "Original file in Downloads must NOT be deleted"
        );

        let installed = list_installed_mods(&mgr, &outcome.instance.id).unwrap();
        assert_eq!(installed.len(), 3);

        cf_stop.store(true, Ordering::SeqCst);
        mr_stop.store(true, Ordering::SeqCst);
        cf_server.join().unwrap();
        mr_server.join().unwrap();
    }

    #[tokio::test]
    async fn curseforge_pack_preserves_downloaded_files_and_queues_failed_to_manual() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().join("koster"));
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let ok_bytes = b"good-mod-binary-payload".to_vec();
        let ok_sha1 = hex::encode(Sha1::digest(&ok_bytes));
        let failed_sha1 = hex::encode(Sha1::digest(b"broken-mod-binary"));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let cf_base = format!("http://{addr}");
        listener.set_nonblocking(true).unwrap();

        let ok_bytes_srv = ok_bytes.clone();
        let ok_sha1_srv = ok_sha1.clone();
        let failed_sha1_srv = failed_sha1.clone();
        let cf_base_srv = cf_base.clone();

        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);

        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0_u8; 8192];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first = req.lines().next().unwrap_or("");
                        let mut parts = first.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("/");

                        let (status, ctype, body): (&str, &str, Vec<u8>) =
                            if method == "POST" && path == "/v1/mods/files" {
                                let json = serde_json::json!({
                                    "data": [
                                        {
                                            "id": 4001,
                                            "modId": 1001,
                                            "displayName": "OK Mod 1.0",
                                            "fileName": "ok-mod.jar",
                                            "downloadUrl": format!("{cf_base_srv}/dl/ok-mod.jar"),
                                            "hashes": [{ "algo": 1, "value": ok_sha1_srv }]
                                        },
                                        {
                                            "id": 4002,
                                            "modId": 1002,
                                            "displayName": "Flaky Mod 2.0",
                                            "fileName": "flaky-mod.jar",
                                            "downloadUrl": format!("{cf_base_srv}/dl/flaky-mod.jar"),
                                            "hashes": [{ "algo": 1, "value": failed_sha1_srv }]
                                        }
                                    ]
                                });
                                ("200 OK", "application/json", json.to_string().into_bytes())
                            } else if method == "POST" && path == "/v1/mods" {
                                let json = serde_json::json!({
                                    "data": [
                                        {
                                            "id": 1001,
                                            "name": "OK Mod",
                                            "slug": "ok-mod",
                                            "classId": 6,
                                            "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/ok-mod" }
                                        },
                                        {
                                            "id": 1002,
                                            "name": "Flaky Mod",
                                            "slug": "flaky-mod",
                                            "classId": 6,
                                            "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/flaky-mod" }
                                        }
                                    ]
                                });
                                ("200 OK", "application/json", json.to_string().into_bytes())
                            } else if path == "/dl/ok-mod.jar" {
                                if method == "HEAD" {
                                    ("405 Method Not Allowed", "text/plain", Vec::new())
                                } else {
                                    ("200 OK", "application/java-archive", ok_bytes_srv.clone())
                                }
                            } else if path == "/dl/flaky-mod.jar" {
                                if method == "HEAD" {
                                    ("405 Method Not Allowed", "text/plain", Vec::new())
                                } else {
                                    (
                                        "500 Internal Server Error",
                                        "text/plain",
                                        b"upstream error".to_vec(),
                                    )
                                }
                            } else {
                                ("404 Not Found", "text/plain", Vec::new())
                            };

                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let manifest = serde_json::json!({
            "minecraft": {
                "version": "1.21.1",
                "modLoaders": [{ "id": "neoforge-21.1.72", "primary": true }]
            },
            "name": "Resilient Pack",
            "version": "1.0",
            "overrides": "overrides",
            "files": [
                { "projectID": 1001, "fileID": 4001, "required": true },
                { "projectID": 1002, "fileID": 4002, "required": true }
            ]
        });

        let cf_zip = tmp.path().join("resilient.zip");
        write_zip_entries(
            &cf_zip,
            &[
                ("manifest.json", manifest.to_string().as_bytes()),
                ("overrides/options.txt", b"fov:0.0\n"),
            ],
        );

        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let cfg = AppConfig::default();

        let outcome = install_curseforge_pack_from_file_with_bases(
            &http,
            &cf_base,
            &cf_base,
            "fake-key",
            &cfg,
            &mgr,
            &cf_zip,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        // Instance must be preserved with OK Mod + overrides, while Flaky Mod lands in pending_manual
        assert!(mgr.get(&outcome.instance.id).is_ok());
        assert_eq!(outcome.downloaded_files, 1);
        assert_eq!(outcome.extracted_overrides, 1);
        assert_eq!(outcome.pending_manual.len(), 1);
        assert_eq!(outcome.pending_manual[0].file_name, "flaky-mod.jar");
        assert_eq!(outcome.pending_manual[0].mod_name, "Flaky Mod");
        assert_eq!(
            outcome.pending_manual[0].expected_sha1.as_deref(),
            Some(failed_sha1.as_str())
        );
        assert_eq!(
            outcome.pending_manual[0].website_url,
            "https://www.curseforge.com/minecraft/mc-mods/flaky-mod/files/4002"
        );

        let game_dir = mgr.game_dir(&outcome.instance.id).unwrap();
        assert_eq!(fs::read(game_dir.join("mods/ok-mod.jar")).unwrap(), ok_bytes);
        assert_eq!(
            fs::read_to_string(game_dir.join("options.txt")).unwrap(),
            "fov:0.0\n"
        );

        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }

    #[test]
    fn infer_image_ext_and_extract_archive_icon() {
        // 1. Magic-byte detection takes precedence over URL suffix
        assert_eq!(infer_image_ext("https://cdn.example/img.jpg", b"\x89PNG\r\n\x1a\nrest"), "png");
        assert_eq!(infer_image_ext("https://cdn.example/img.png", &[0xFF, 0xD8, 0xFF, 0xE0]), "jpg");
        assert_eq!(infer_image_ext("https://cdn.example/img.png", b"RIFF1234WEBPdata"), "webp");
        assert_eq!(infer_image_ext("https://cdn.example/img.png", b"GIF89a..."), "gif");
        assert_eq!(infer_image_ext("https://cdn.example/img.png", b"  <svg viewBox=\"0 0 16 16\"/>"), "svg");
        // URL fallback when bytes have unknown header
        assert_eq!(infer_image_ext("https://cdn.example/cover.webp?v=2", b"unknown"), "webp");
        assert_eq!(infer_image_ext("https://cdn.example/cover.jpeg", b"unknown"), "jpg");
        assert_eq!(infer_image_ext("https://cdn.example/noext", b"unknown"), "png");

        let tmp = tempdir().unwrap();

        // 2. Root icon.png wins over overrides/pack.png
        let root_png = b"\x89PNG\r\n\x1a\nroot-icon-data";
        let override_png = b"\x89PNG\r\n\x1a\noverride-pack-data";
        let zip_root = tmp.path().join("with-root-icon.zip");
        write_zip_entries(
            &zip_root,
            &[
                ("manifest.json", b"{}"),
                ("overrides/pack.png", override_png),
                ("icon.png", root_png),
            ],
        );
        let (ext, bytes) = extract_modpack_archive_icon(&zip_root).unwrap();
        assert_eq!(ext, "png");
        assert_eq!(bytes, root_png);

        // 3. Fallback to overrides/pack.png when root icon is absent
        let zip_overrides = tmp.path().join("with-override-icon.zip");
        write_zip_entries(
            &zip_overrides,
            &[
                ("manifest.json", b"{}"),
                ("overrides/pack.png", override_png),
            ],
        );
        let (ext2, bytes2) = extract_modpack_archive_icon(&zip_overrides).unwrap();
        assert_eq!(ext2, "png");
        assert_eq!(bytes2, override_png);

        // 4. Zip Slip paths and unrelated nested icons are ignored safely
        let zip_bad = tmp.path().join("zip-slip-icon.zip");
        write_zip_entries(
            &zip_bad,
            &[
                ("../icon.png", root_png),
                ("overrides/deep/nested/icon.png", root_png),
            ],
        );
        assert!(extract_modpack_archive_icon(&zip_bad).is_none());
    }

    #[test]
    fn parse_modrinth_cdn_url_extracts_project_and_version_ids() {
        assert_eq!(
            parse_modrinth_cdn_url(
                "https://cdn.modrinth.com/data/AANobbMI/versions/rAfhHfow/sodium-fabric-0.6.0.jar"
            ),
            Some(("AANobbMI".to_string(), "rAfhHfow".to_string()))
        );
        assert_eq!(
            parse_modrinth_cdn_url(
                "https://cdn-raw.modrinth.com/data/Q1vvjJYV/versions/x9k2Lm1p/BSL_v10.1.3.zip?dl=1"
            ),
            Some(("Q1vvjJYV".to_string(), "x9k2Lm1p".to_string()))
        );
        assert_eq!(
            parse_modrinth_cdn_url(
                "https://mirror.example.org/modrinth/data/HVnmMxH1/versions/v1_2-3/ComplementaryUnbound_r5.7.1.zip"
            ),
            Some(("HVnmMxH1".to_string(), "v1_2-3".to_string()))
        );
        assert_eq!(
            parse_modrinth_cdn_url("https://mediafilez.forgecdn.net/files/1234/567/mod.jar"),
            None
        );
        assert_eq!(
            parse_modrinth_cdn_url("https://cdn.modrinth.com/data/../versions/bad/file.jar"),
            None
        );
        assert_eq!(
            parse_modrinth_cdn_url("https://cdn.modrinth.com/data/AANobbMI/files/abc/mod.jar"),
            None
        );
    }

    #[tokio::test]
    async fn archived_curseforge_file_uses_files_all_url_and_prefix_pickup() {
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().join("koster"));
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let cf_base = format!("http://{addr}");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);

        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first = req.lines().next().unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("");

                        let body = if path == "/v1/mods/files" {
                            serde_json::json!({
                                "data": [{
                                    "id": 7870334,
                                    "modId": 991122,
                                    "displayName": "BookOfDragons-1.20.1-1.0.jar",
                                    "fileName": "BookOfDragons-1.20.1-1.0.jar",
                                    "downloadUrl": null,
                                    "isAvailable": false,
                                    "fileStatus": 8,
                                    "hashes": [{ "algo": 1, "value": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }]
                                }]
                            })
                            .to_string()
                        } else if path == "/v1/mods" {
                            serde_json::json!({
                                "data": [{
                                    "id": 991122,
                                    "name": "Book of Dragons",
                                    "slug": "book-of-dragons",
                                    "classId": 6,
                                    "links": {
                                        "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons"
                                    }
                                }]
                            })
                            .to_string()
                        } else {
                            "{}".to_string()
                        };

                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let manifest = serde_json::json!({
            "minecraft": {
                "version": "1.20.1",
                "modLoaders": [{ "id": "forge-47.3.0", "primary": true }]
            },
            "name": "Archived Test Pack",
            "version": "1.0",
            "overrides": "overrides",
            "files": [
                { "projectID": 991122, "fileID": 7870334, "required": true }
            ]
        });
        let cf_zip = tmp.path().join("archived-pack.zip");
        write_zip_entries(&cf_zip, &[("manifest.json", manifest.to_string().as_bytes())]);

        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let cfg = AppConfig::default();

        let outcome = install_curseforge_pack_from_file_with_bases(
            &http,
            &cf_base,
            &cf_base,
            "fake-key",
            &cfg,
            &mgr,
            &cf_zip,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        assert_eq!(outcome.pending_manual.len(), 1);
        let item = &outcome.pending_manual[0];
        assert_eq!(
            item.website_url,
            "https://www.curseforge.com/minecraft/mc-mods/book-of-dragons/files/all"
        );
        assert!(item.mod_name.contains("версия заархивирована"));
        assert!(item.expected_sha1.is_none());

        // Simulate user downloading a newer version of Book of Dragons into Downloads
        let dl_dir = tmp.path().join("downloads");
        fs::create_dir_all(&dl_dir).unwrap();
        let newer_bytes = b"newer-book-of-dragons-jar";
        fs::write(dl_dir.join("BookOfDragons-1.20.1-2.5.jar"), newer_bytes).unwrap();

        let pickup = scan_and_pickup_manual_downloads(
            &mgr,
            &outcome.instance.id,
            &outcome.pending_manual,
            &[dl_dir],
        )
        .unwrap();
        assert_eq!(pickup.picked_up.len(), 1);
        assert!(pickup.remaining.is_empty());

        let mods = list_installed_mods(&mgr, &outcome.instance.id).unwrap();
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].filename, "BookOfDragons-1.20.1-2.5.jar");

        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }
}
