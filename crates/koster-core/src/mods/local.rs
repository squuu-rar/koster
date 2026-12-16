use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::error::{KosterError, Result};
use crate::fs_util::{replace_file_atomic, write_json_atomic};
use crate::instances::InstanceManager;
use crate::mods::modrinth::{
    MODRINTH_API_BASE, fetch_modrinth_projects_batch_with_base,
    lookup_modrinth_files_by_sha1_with_base,
};
use crate::mods::types::{ContentKind, InstalledModEntry, InstalledModMeta, ModSource};
use crate::net::{HashAlgorithm, HttpClient, compute_file_hash};

const DISABLED_SUFFIX: &str = ".disabled";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ContentMetaRegistry {
    items: HashMap<String, InstalledModMeta>,
}

/// Validates that `filename` is a single safe path segment without separators or traversal.
pub fn validate_safe_filename(filename: &str) -> Result<()> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed != filename
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(KosterError::InvalidName(format!(
            "Unsafe mod filename: '{filename}'"
        )));
    }

    let mut comps = Path::new(trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(KosterError::InvalidName(format!(
            "Filename must be a single path segment: '{filename}'"
        ))),
    }
}

/// Sanitizes a filename returned by an external API before writing into `game/<subdir>/`.
pub fn sanitize_download_filename(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let candidate = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    validate_safe_filename(candidate)?;
    Ok(candidate.to_string())
}

/// Returns the canonical base filename without a trailing `.disabled` suffix.
pub fn base_filename(filename: &str) -> &str {
    filename.strip_suffix(DISABLED_SUFFIX).unwrap_or(filename)
}

fn content_dir(mgr: &InstanceManager, instance_id: &str, kind: ContentKind) -> Result<PathBuf> {
    Ok(mgr.game_dir(instance_id)?.join(kind.game_subdir()))
}

fn meta_path(mgr: &InstanceManager, instance_id: &str, kind: ContentKind) -> PathBuf {
    mgr.paths()
        .instance_dir(instance_id)
        .join(kind.meta_filename())
}

fn load_registry(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
) -> Result<ContentMetaRegistry> {
    let path = meta_path(mgr, instance_id, kind);
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<ContentMetaRegistry>(&bytes) {
            Ok(reg) => Ok(reg),
            Err(err) => {
                warn!(
                    path = %path.display(),
                    error = %err,
                    "Could not parse content metadata registry; starting fresh"
                );
                Ok(ContentMetaRegistry::default())
            }
        },
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(ContentMetaRegistry::default()),
        Err(err) => Err(err.into()),
    }
}

fn save_registry(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    registry: &ContentMetaRegistry,
) -> Result<()> {
    write_json_atomic(&meta_path(mgr, instance_id, kind), registry)
}

fn matches_content_file(filename: &str, kind: ContentKind) -> Option<bool> {
    let lower = filename.to_ascii_lowercase();
    let ext = kind.primary_extension();
    let disabled_ext = format!("{ext}{DISABLED_SUFFIX}");

    if lower.ends_with(ext) {
        Some(true)
    } else if lower.ends_with(&disabled_ext) {
        Some(false)
    } else {
        None
    }
}

/// Lists all installed files of `kind` (`Mods`, `ResourcePacks`, or `Shaders`) in an instance.
pub fn list_installed_content(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
) -> Result<Vec<InstalledModEntry>> {
    let dir = content_dir(mgr, instance_id, kind)?;
    let registry = load_registry(mgr, instance_id, kind)?;

    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };

    let mut result = Vec::new();
    for entry in entries {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_file() {
            continue;
        }
        let Some(filename) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Some(enabled) = matches_content_file(&filename, kind) else {
            continue;
        };

        let file_size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let base = base_filename(&filename);
        let meta = registry.items.get(base).cloned();

        result.push(InstalledModEntry {
            filename,
            enabled,
            file_size_bytes,
            meta,
        });
    }

    result.sort_by(|a, b| {
        let name_a = a
            .meta
            .as_ref()
            .map(|m| m.name.as_str())
            .unwrap_or(a.filename.as_str())
            .to_ascii_lowercase();
        let name_b = b
            .meta
            .as_ref()
            .map(|m| m.name.as_str())
            .unwrap_or(b.filename.as_str())
            .to_ascii_lowercase();
        name_a
            .cmp(&name_b)
            .then_with(|| a.filename.to_ascii_lowercase().cmp(&b.filename.to_ascii_lowercase()))
    });

    Ok(result)
}

/// Lists installed mods (`*.jar` and `*.jar.disabled`) in `<instance>/game/mods/`.
pub fn list_installed_mods(
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<Vec<InstalledModEntry>> {
    list_installed_content(mgr, instance_id, ContentKind::Mods)
}

/// Toggles an installed content file between enabled (`foo.jar`/`foo.zip`) and disabled (`*.disabled`).
pub fn toggle_content(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    filename: &str,
) -> Result<InstalledModEntry> {
    validate_safe_filename(filename)?;
    let Some(currently_enabled) = matches_content_file(filename, kind) else {
        return Err(KosterError::InvalidName(format!(
            "Unsupported content filename: '{filename}'"
        )));
    };

    let dir = content_dir(mgr, instance_id, kind)?;
    let src = dir.join(filename);
    if !src.is_file() {
        return Err(KosterError::Io(std::io::Error::new(
            ErrorKind::NotFound,
            format!("File not found: '{filename}'"),
        )));
    }

    let new_filename = if currently_enabled {
        format!("{filename}{DISABLED_SUFFIX}")
    } else {
        base_filename(filename).to_string()
    };

    let dst = dir.join(&new_filename);
    replace_file_atomic(&src, &dst)?;

    let file_size_bytes = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    let registry = load_registry(mgr, instance_id, kind)?;
    let meta = registry.items.get(base_filename(&new_filename)).cloned();

    Ok(InstalledModEntry {
        filename: new_filename,
        enabled: !currently_enabled,
        file_size_bytes,
        meta,
    })
}

/// Toggles a mod file in `game/mods/` between `foo.jar` and `foo.jar.disabled`.
pub fn toggle_mod(
    mgr: &InstanceManager,
    instance_id: &str,
    filename: &str,
) -> Result<InstalledModEntry> {
    toggle_content(mgr, instance_id, ContentKind::Mods, filename)
}

/// Permanently deletes a content file and removes its metadata entry from the registry.
pub fn remove_content(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    filename: &str,
) -> Result<()> {
    validate_safe_filename(filename)?;
    let dir = content_dir(mgr, instance_id, kind)?;
    let target = dir.join(filename);

    if target.is_file() {
        fs::remove_file(&target)?;
    }

    let mut registry = load_registry(mgr, instance_id, kind)?;
    let base = base_filename(filename).to_string();
    if registry.items.remove(&base).is_some() {
        save_registry(mgr, instance_id, kind, &registry)?;
    }

    Ok(())
}

/// Permanently deletes a mod file (`*.jar` or `*.jar.disabled`) and removes its `mods_meta.json` entry.
pub fn remove_mod(mgr: &InstanceManager, instance_id: &str, filename: &str) -> Result<()> {
    remove_content(mgr, instance_id, ContentKind::Mods, filename)
}

/// Records installed content metadata atomically in the instance sidecar registry.
pub fn record_installed_content(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    mut meta: InstalledModMeta,
) -> Result<()> {
    validate_safe_filename(&meta.filename)?;
    let base = base_filename(&meta.filename).to_string();
    meta.filename = base.clone();

    let mut registry = load_registry(mgr, instance_id, kind)?;
    registry.items.insert(base, meta);
    save_registry(mgr, instance_id, kind, &registry)
}

/// Records multiple installed content metadata entries atomically with a single disk write.
pub fn record_installed_content_batch(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    metas: Vec<InstalledModMeta>,
) -> Result<usize> {
    if metas.is_empty() {
        return Ok(0);
    }
    let mut registry = load_registry(mgr, instance_id, kind)?;
    let mut count = 0_usize;
    for mut meta in metas {
        if validate_safe_filename(&meta.filename).is_err() {
            continue;
        }
        let base = base_filename(&meta.filename).to_string();
        meta.filename = base.clone();
        registry.items.insert(base, meta);
        count += 1;
    }
    if count > 0 {
        save_registry(mgr, instance_id, kind, &registry)?;
    }
    Ok(count)
}

/// Scans an instance's content directory (`mods`, `resourcepacks`, or `shaderpacks`) for files
/// lacking sidecar metadata (`entry.meta.is_none()`), hashes them with SHA-1 on a blocking thread,
/// queries Modrinth `/v2/version_files` (in chunks of 100) + `/v2/projects?ids=[...]`, and
/// persists recognized records into `*_meta.json`.
pub async fn index_untracked_content(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
) -> Result<usize> {
    index_untracked_content_with_base(http, MODRINTH_API_BASE, mgr, instance_id, kind).await
}

pub async fn index_untracked_content_with_base(
    http: &HttpClient,
    modrinth_base: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
) -> Result<usize> {
    if kind == ContentKind::Modpacks {
        return Ok(0);
    }

    let mgr_scan = mgr.clone();
    let inst_scan = instance_id.to_string();
    let untracked_hashes: Vec<(String, String)> = tokio::task::spawn_blocking(move || -> Result<_> {
        let entries = list_installed_content(&mgr_scan, &inst_scan, kind)?;
        let dir = content_dir(&mgr_scan, &inst_scan, kind)?;
        let mut out = Vec::new();
        for entry in entries {
            if entry.meta.is_some() {
                continue;
            }
            let file_path = dir.join(&entry.filename);
            match compute_file_hash(&file_path, HashAlgorithm::Sha1) {
                Ok(sha1) if !sha1.is_empty() => out.push((entry.filename, sha1)),
                Ok(_) => {}
                Err(err) => {
                    warn!(
                        file = %file_path.display(),
                        error = %err,
                        "Skipping untracked file that could not be hashed"
                    );
                }
            }
        }
        Ok(out)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    if untracked_hashes.is_empty() {
        return Ok(0);
    }

    let hash_list: Vec<String> = untracked_hashes.iter().map(|(_, h)| h.clone()).collect();
    let matched = lookup_modrinth_files_by_sha1_with_base(http, modrinth_base, &hash_list).await?;
    if matched.is_empty() {
        return Ok(0);
    }

    let project_ids: Vec<String> = matched.values().map(|m| m.project_id.clone()).collect();
    let briefs = fetch_modrinth_projects_batch_with_base(http, modrinth_base, &project_ids).await;

    let mut metas_to_record: Vec<InstalledModMeta> = Vec::new();
    for (filename, sha1) in untracked_hashes {
        let Some(hit) = matched.get(&sha1) else {
            continue;
        };
        let brief = briefs.get(&hit.project_id);
        let base = base_filename(&filename).to_string();
        let fallback_name = Path::new(&base)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&base)
            .to_string();

        let name = brief
            .map(|b| b.title.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_name);
        let slug = brief
            .map(|b| b.slug.trim().to_string())
            .filter(|s| !s.is_empty());
        let icon_url = brief.and_then(|b| b.icon_url.clone());

        metas_to_record.push(InstalledModMeta {
            filename: base,
            name,
            source: ModSource::Modrinth,
            project_id: Some(hit.project_id.clone()),
            slug,
            version_id: Some(hit.version_id.clone()),
            version_number: (!hit.version_number.trim().is_empty())
                .then(|| hit.version_number.clone()),
            icon_url,
            installed_by_optimizer: false,
            incompatible_ids: Vec::new(),
        });
    }

    if metas_to_record.is_empty() {
        return Ok(0);
    }

    let mgr_save = mgr.clone();
    let inst_save = instance_id.to_string();
    tokio::task::spawn_blocking(move || {
        record_installed_content_batch(&mgr_save, &inst_save, kind, metas_to_record)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))?
}

/// Records installed mod metadata in `<instance>/mods_meta.json`.
pub fn record_installed_mod(
    mgr: &InstanceManager,
    instance_id: &str,
    meta: InstalledModMeta,
) -> Result<()> {
    record_installed_content(mgr, instance_id, ContentKind::Mods, meta)
}

/// Removes a specific list of mod filenames (checking both enabled and `.disabled` variants)
/// and cleans their entries from `mods_meta.json`. Used when reverting optimization backups.
pub fn remove_mods_by_filenames(
    mgr: &InstanceManager,
    instance_id: &str,
    filenames: &[String],
) -> Result<Vec<String>> {
    let dir = content_dir(mgr, instance_id, ContentKind::Mods)?;
    let mut registry = load_registry(mgr, instance_id, ContentKind::Mods)?;
    let mut removed = Vec::new();
    let mut registry_dirty = false;

    for raw in filenames {
        if validate_safe_filename(raw).is_err() {
            continue;
        }
        let base = base_filename(raw);
        let enabled_path = dir.join(base);
        let disabled_path = dir.join(format!("{base}{DISABLED_SUFFIX}"));

        let mut deleted_any = false;
        if enabled_path.is_file() {
            fs::remove_file(&enabled_path)?;
            deleted_any = true;
        }
        if disabled_path.is_file() {
            fs::remove_file(&disabled_path)?;
            deleted_any = true;
        }

        if registry.items.remove(base).is_some() {
            registry_dirty = true;
        }
        if deleted_any {
            removed.push(base.to_string());
        }
    }

    if registry_dirty {
        save_registry(mgr, instance_id, ContentKind::Mods, &registry)?;
    }

    Ok(removed)
}

/// Removes any previously installed files belonging to the same `(source, project_id | slug)`
/// except `keep_filename`, preventing duplicate mod JARs when switching versions or updating.
pub fn remove_existing_project_files(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    source: ModSource,
    project_id: Option<&str>,
    slug: Option<&str>,
    keep_filename: Option<&str>,
) -> Result<Vec<String>> {
    let dir = content_dir(mgr, instance_id, kind)?;
    let mut registry = load_registry(mgr, instance_id, kind)?;
    let keep_base = keep_filename.map(base_filename);

    let to_remove: Vec<String> = registry
        .items
        .iter()
        .filter(|(fname, meta)| {
            if meta.source != source {
                return false;
            }
            if keep_base.is_some_and(|kb| kb.eq_ignore_ascii_case(fname)) {
                return false;
            }
            let id_match = project_id.is_some_and(|pid| {
                meta.project_id
                    .as_deref()
                    .is_some_and(|m_pid| m_pid.eq_ignore_ascii_case(pid))
            });
            let slug_match = slug.is_some_and(|s| {
                meta.slug
                    .as_deref()
                    .is_some_and(|m_slug| m_slug.eq_ignore_ascii_case(s))
            });
            id_match || slug_match
        })
        .map(|(fname, _)| fname.clone())
        .collect();

    let mut removed = Vec::new();
    for base in &to_remove {
        if validate_safe_filename(base).is_err() {
            continue;
        }
        let enabled_path = dir.join(base);
        let disabled_path = dir.join(format!("{base}{DISABLED_SUFFIX}"));

        if enabled_path.is_file() {
            fs::remove_file(&enabled_path)?;
        }
        if disabled_path.is_file() {
            fs::remove_file(&disabled_path)?;
        }
        registry.items.remove(base);
        removed.push(base.clone());
    }

    if !removed.is_empty() {
        save_registry(mgr, instance_id, kind, &registry)?;
    }

    Ok(removed)
}

/// Checks whether a project from `source` (matched by `project_id` or `slug`) is already installed on disk.
pub fn is_project_installed(
    mgr: &InstanceManager,
    instance_id: &str,
    kind: ContentKind,
    source: ModSource,
    project_id: Option<&str>,
    slug: Option<&str>,
) -> Result<bool> {
    let installed = list_installed_content(mgr, instance_id, kind)?;
    Ok(installed.iter().any(|entry| {
        let Some(meta) = &entry.meta else {
            return false;
        };
        if meta.source != source {
            return false;
        }
        let id_match = project_id.is_some_and(|pid| {
            meta.project_id
                .as_deref()
                .is_some_and(|m_pid| m_pid.eq_ignore_ascii_case(pid))
        });
        let slug_match = slug.is_some_and(|s| {
            meta.slug
                .as_deref()
                .is_some_and(|m_slug| m_slug.eq_ignore_ascii_case(s))
        });
        id_match || slug_match
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instances::ModLoader;
    use crate::paths::KosterPaths;
    use tempfile::tempdir;

    #[test]
    fn local_mod_list_toggle_remove_and_traversal_protection() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let inst = mgr
            .create(
                "ModsTest",
                "1.21.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                None,
            )
            .unwrap();
        let mods_dir = mgr.game_dir(&inst.id).unwrap().join("mods");

        fs::write(mods_dir.join("sodium-0.6.0.jar"), b"jar-bytes").unwrap();
        fs::write(mods_dir.join("notes.txt"), b"ignored").unwrap();

        record_installed_mod(
            &mgr,
            &inst.id,
            InstalledModMeta {
                filename: "sodium-0.6.0.jar".to_string(),
                name: "Sodium".to_string(),
                source: ModSource::Modrinth,
                project_id: Some("AANobbMI".to_string()),
                slug: Some("sodium".to_string()),
                version_id: Some("v1".to_string()),
                version_number: Some("0.6.0".to_string()),
                installed_by_optimizer: true,
                icon_url: None,
                incompatible_ids: Vec::new(),
            },
        )
        .unwrap();

        let listed = list_installed_mods(&mgr, &inst.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].filename, "sodium-0.6.0.jar");
        assert!(listed[0].enabled);
        assert_eq!(listed[0].meta.as_ref().unwrap().name, "Sodium");

        // Toggle off -> .jar.disabled (metadata still matched!)
        let disabled = toggle_mod(&mgr, &inst.id, "sodium-0.6.0.jar").unwrap();
        assert_eq!(disabled.filename, "sodium-0.6.0.jar.disabled");
        assert!(!disabled.enabled);
        assert_eq!(disabled.meta.as_ref().unwrap().name, "Sodium");
        assert!(mods_dir.join("sodium-0.6.0.jar.disabled").is_file());

        // Toggle back on -> .jar
        let re_enabled = toggle_mod(&mgr, &inst.id, "sodium-0.6.0.jar.disabled").unwrap();
        assert_eq!(re_enabled.filename, "sodium-0.6.0.jar");
        assert!(re_enabled.enabled);

        // Path traversal must be rejected on both toggle and remove
        assert!(toggle_mod(&mgr, &inst.id, "../evil.jar").is_err());
        assert!(remove_mod(&mgr, &inst.id, "../evil.jar").is_err());
        assert!(remove_mod(&mgr, &inst.id, "sub/mod.jar").is_err());

        // Remove cleans disk and metadata
        remove_mod(&mgr, &inst.id, "sodium-0.6.0.jar").unwrap();
        assert!(list_installed_mods(&mgr, &inst.id).unwrap().is_empty());
        assert!(!mods_dir.join("sodium-0.6.0.jar").exists());
    }

    #[tokio::test]
    async fn index_untracked_content_indexes_shaders_via_sha1_and_is_idempotent() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use sha1::{Digest, Sha1};

        use crate::config::{MirrorConfig, ProxyConfig};

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().join("koster"));
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);
        let inst = mgr
            .create("Craftoria", "1.21.1", ModLoader::Vanilla, None)
            .unwrap();

        let shader_dir = mgr.game_dir(&inst.id).unwrap().join("shaderpacks");
        fs::create_dir_all(&shader_dir).unwrap();
        let bsl_bytes = b"fake-bsl-shader-zip-bytes";
        let bsl_sha1 = hex::encode(Sha1::digest(bsl_bytes));
        fs::write(shader_dir.join("BSL_v10.1.3.zip"), bsl_bytes).unwrap();
        fs::write(shader_dir.join("CustomUnknown.zip"), b"untracked-custom").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let sha_srv = bsl_sha1.clone();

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

                        let body = if path == "/v2/version_files" {
                            serde_json::json!({
                                sha_srv.as_str(): {
                                    "id": "verBSL10",
                                    "project_id": "Q1vvjJYV",
                                    "name": "BSL v10.1.3",
                                    "version_number": "10.1.3",
                                    "version_type": "release",
                                    "date_published": "2026-01-01T00:00:00Z",
                                    "downloads": 100000,
                                    "files": [{
                                        "url": "https://cdn.modrinth.com/data/Q1vvjJYV/versions/verBSL10/BSL_v10.1.3.zip",
                                        "filename": "BSL_v10.1.3.zip",
                                        "primary": true,
                                        "size": 25,
                                        "hashes": { "sha1": sha_srv.as_str() }
                                    }],
                                    "dependencies": []
                                }
                            })
                            .to_string()
                        } else if path.starts_with("/v2/projects?ids=") {
                            serde_json::json!([{
                                "id": "Q1vvjJYV",
                                "slug": "bsl-shaders",
                                "title": "BSL Shaders",
                                "icon_url": "https://cdn.modrinth.com/data/Q1vvjJYV/icon.png"
                            }])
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
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let base = format!("http://{addr}");

        let indexed = index_untracked_content_with_base(
            &http,
            &base,
            &mgr,
            &inst.id,
            ContentKind::Shaders,
        )
        .await
        .unwrap();
        assert_eq!(indexed, 1);

        let entries = list_installed_content(&mgr, &inst.id, ContentKind::Shaders).unwrap();
        let bsl = entries
            .iter()
            .find(|e| e.filename == "BSL_v10.1.3.zip")
            .unwrap();
        let meta = bsl.meta.as_ref().unwrap();
        assert_eq!(meta.source, ModSource::Modrinth);
        assert_eq!(meta.project_id.as_deref(), Some("Q1vvjJYV"));
        assert_eq!(meta.slug.as_deref(), Some("bsl-shaders"));
        assert_eq!(meta.name, "BSL Shaders");
        assert_eq!(meta.version_number.as_deref(), Some("10.1.3"));

        // Second run: BSL already has metadata, CustomUnknown returns no match -> 0 new records
        let indexed_again = index_untracked_content_with_base(
            &http,
            &base,
            &mgr,
            &inst.id,
            ContentKind::Shaders,
        )
        .await
        .unwrap();
        assert_eq!(indexed_again, 0);

        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }
}
