use std::fs;
use std::io::{Cursor, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tracing::{info, warn};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::accounts::{Account, AccountStore, SkinModel};
use crate::error::{KosterError, Result};
use crate::fs_util::{write_bytes_atomic, write_json_atomic};
use crate::paths::KosterPaths;

/// Maximum allowed size of an uploaded Minecraft skin PNG (2 MiB).
pub const MAX_SKIN_BYTES: usize = 2 * 1024 * 1024;

/// Filename of the auto-managed Vanilla skin resource pack inside `<game_dir>/resourcepacks/`.
pub const KOSTER_SKIN_PACK_FILENAME: &str = "koster-local-skin.zip";

const KOSTER_SKIN_PACK_ENTRY: &str = "file/koster-local-skin.zip";
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Default player texture names introduced in Minecraft 1.19.3+.
const MODERN_DEFAULT_SKIN_NAMES: [&str; 9] = [
    "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
];

/// Saved local skin entry inside `<data_dir>/skins/library/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySkinEntry {
    pub filename: String,
    pub display_name: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
}

/// Describes how a local account skin was synchronized into the game directory before launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppliedSkinMode {
    None,
    CustomSkinLoader,
    VanillaResourcePack,
}

/// Parses `(width, height)` directly from a PNG's IHDR header without external image crates.
pub fn parse_png_dimensions(bytes: &[u8]) -> Result<(u32, u32)> {
    if bytes.len() < 24 || &bytes[0..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return Err(KosterError::InvalidConfig(
            "Файл скина должен быть корректным PNG-изображением".to_string(),
        ));
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Ok((width, height))
}

/// Validates that `bytes` is a valid Minecraft skin PNG (`64×64`, `64×32`, or HD multiples up to `1024×1024`).
pub fn validate_minecraft_skin_png(bytes: &[u8]) -> Result<(u32, u32)> {
    if bytes.is_empty() || bytes.len() > MAX_SKIN_BYTES {
        return Err(KosterError::InvalidConfig(format!(
            "Размер файла скина должен быть от 1 байта до {} МБ",
            MAX_SKIN_BYTES / (1024 * 1024)
        )));
    }
    let (w, h) = parse_png_dimensions(bytes)?;
    let valid_dims = (64..=1024).contains(&w) && w % 64 == 0 && (h == w || h == w / 2);
    if !valid_dims {
        return Err(KosterError::InvalidConfig(format!(
            "Скин Minecraft должен быть PNG формата 64×64 или 64×32 (или HD 1:1 / 2:1), обнаружено {w}×{h}"
        )));
    }
    Ok((w, h))
}

/// Validates a single-segment `.png` skin filename against path traversal.
pub fn is_safe_skin_filename(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains("..")
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.ends_with(".png") {
        return false;
    }
    let mut comps = Path::new(trimmed).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

/// Resolves the validated on-disk path of an account's local skin PNG, if configured and present.
pub fn account_skin_path(paths: &KosterPaths, account: &Account) -> Option<PathBuf> {
    let fname = account.skin_file.as_deref()?.trim();
    if !is_safe_skin_filename(fname) {
        return None;
    }
    let path = paths.skins_dir().join(fname);
    path.is_file().then_some(path)
}

/// Resolves the validated on-disk path of a saved library skin PNG.
pub fn library_skin_path(paths: &KosterPaths, filename: &str) -> Option<PathBuf> {
    if !is_safe_skin_filename(filename) {
        return None;
    }
    let path = paths.skins_library_dir().join(filename.trim());
    path.is_file().then_some(path)
}

/// Lists all valid Minecraft skin PNGs stored in `<data_dir>/skins/library/`.
pub fn list_library_skins(paths: &KosterPaths) -> Result<Vec<LibrarySkinEntry>> {
    let dir = paths.skins_library_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let filename = entry.file_name().to_string_lossy().into_owned();
        if !is_safe_skin_filename(&filename) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok((width, height)) = validate_minecraft_skin_png(&bytes) else {
            continue;
        };
        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&filename)
            .replace(['_', '-'], " ");
        out.push(LibrarySkinEntry {
            filename,
            display_name,
            width,
            height,
            size_bytes: bytes.len() as u64,
        });
    }

    out.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    Ok(out)
}

fn sanitize_skin_stem_str(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            cleaned.push(ch);
        } else if ch.is_whitespace() && !cleaned.ends_with('_') {
            cleaned.push('_');
        }
    }
    let trimmed = cleaned.trim_matches(['_', '-']);
    if trimmed.is_empty() {
        "skin".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn sanitize_skin_stem(source_path: &Path) -> String {
    let raw = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("skin");
    sanitize_skin_stem_str(raw)
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

fn save_bytes_to_skin_library_inner(
    paths: &KosterPaths,
    base_stem: &str,
    bytes: &[u8],
) -> Result<String> {
    let lib_dir = paths.skins_library_dir();
    fs::create_dir_all(&lib_dir)?;

    let target_hash = sha256_bytes(bytes);
    if let Ok(entries) = fs::read_dir(&lib_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !is_safe_skin_filename(&fname) {
                continue;
            }
            if let Ok(existing) = fs::read(&path)
                && sha256_bytes(&existing) == target_hash
            {
                return Ok(fname);
            }
        }
    }

    let safe_stem = sanitize_skin_stem_str(base_stem);
    let mut candidate = format!("{safe_stem}.png");
    let mut idx = 2u32;
    while lib_dir.join(&candidate).exists() {
        candidate = format!("{safe_stem}-{idx}.png");
        idx += 1;
    }

    write_bytes_atomic(&lib_dir.join(&candidate), bytes)?;
    Ok(candidate)
}

/// Validates PNG bytes and saves them into `<data_dir>/skins/library/` with SHA-256 deduplication.
pub fn save_skin_bytes_to_library(
    paths: &KosterPaths,
    stem_hint: &str,
    bytes: &[u8],
) -> Result<LibrarySkinEntry> {
    let (width, height) = validate_minecraft_skin_png(bytes)?;
    let filename = save_bytes_to_skin_library_inner(paths, stem_hint, bytes)?;
    let display_name = Path::new(&filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&filename)
        .replace(['_', '-'], " ");
    Ok(LibrarySkinEntry {
        filename,
        display_name,
        width,
        height,
        size_bytes: bytes.len() as u64,
    })
}

/// Validates and installs raw Minecraft skin PNG bytes onto `account_id`,
/// also saving a deduplicated copy into the local skin library.
pub fn set_account_skin_from_bytes(
    paths: &KosterPaths,
    store: &mut AccountStore,
    account_id: Uuid,
    stem_hint: &str,
    bytes: &[u8],
    model: SkinModel,
) -> Result<(Account, String)> {
    validate_minecraft_skin_png(bytes)?;

    let skins_dir = paths.skins_dir();
    fs::create_dir_all(&skins_dir)?;

    let acc_filename = format!("acc_{account_id}.png");
    write_bytes_atomic(&skins_dir.join(&acc_filename), bytes)?;
    let lib_filename = save_bytes_to_skin_library_inner(paths, stem_hint, bytes)?;

    let updated = {
        let Some(acc) = store.get_mut(account_id) else {
            return Err(KosterError::AccountNotFound(account_id));
        };
        acc.skin_file = Some(acc_filename);
        acc.skin_model = model;
        acc.clone()
    };
    store.save(paths)?;

    info!(
        account = %updated.username,
        library_file = %lib_filename,
        model = ?model,
        "Updated account local skin"
    );
    Ok((updated, lib_filename))
}

/// Validates and installs a custom PNG skin from `source_path` onto `account_id`,
/// also adding it to the reusable local skin library.
pub fn set_account_skin_from_file(
    paths: &KosterPaths,
    store: &mut AccountStore,
    account_id: Uuid,
    source_path: &Path,
    model: SkinModel,
) -> Result<(Account, String)> {
    let meta = fs::metadata(source_path)?;
    if !meta.is_file() {
        return Err(KosterError::InvalidConfig(
            "Выбранный путь скина не является файлом".to_string(),
        ));
    }
    if meta.len() == 0 || meta.len() > MAX_SKIN_BYTES as u64 {
        return Err(KosterError::InvalidConfig(format!(
            "Размер файла скина должен быть от 1 байта до {} МБ",
            MAX_SKIN_BYTES / (1024 * 1024)
        )));
    }

    let bytes = fs::read(source_path)?;
    let stem = sanitize_skin_stem(source_path);
    set_account_skin_from_bytes(paths, store, account_id, &stem, &bytes, model)
}

/// Returns the filename of the library skin whose SHA-256 matches `account`'s active local skin,
/// if any. Used to highlight the currently equipped local skin inside the wardrobe UI.
pub fn matching_library_skin_for_account(paths: &KosterPaths, account: &Account) -> Option<String> {
    let active_path = account_skin_path(paths, account)?;
    let active_bytes = fs::read(&active_path).ok()?;
    let active_hash = sha256_bytes(&active_bytes);

    let lib_dir = paths.skins_library_dir();
    let entries = fs::read_dir(&lib_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !is_safe_skin_filename(&fname) {
            continue;
        }
        if let Ok(bytes) = fs::read(&path)
            && sha256_bytes(&bytes) == active_hash
        {
            return Some(fname);
        }
    }
    None
}

/// Scans `search_dirs` (e.g. Downloads) for the most recently modified valid Minecraft skin PNG
/// written within `max_age_secs`.
pub fn find_recent_downloaded_skin_png(
    search_dirs: &[PathBuf],
    max_age_secs: u64,
) -> Option<PathBuf> {
    let now = std::time::SystemTime::now();
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;

    for dir in search_dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("png") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.len() == 0 || meta.len() > MAX_SKIN_BYTES as u64 {
                continue;
            }
            let Ok(modified) = meta.modified() else {
                continue;
            };
            if let Ok(age) = now.duration_since(modified)
                && age.as_secs() > max_age_secs
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            if validate_minecraft_skin_png(&bytes).is_err() {
                continue;
            }
            let is_newer = match &best {
                Some((prev_time, _)) => modified > *prev_time,
                None => true,
            };
            if is_newer {
                best = Some((modified, path));
            }
        }
    }

    best.map(|(_, path)| path)
}

/// Assigns an existing skin from `<data_dir>/skins/library/` onto `account_id`.
pub fn select_account_skin_from_library(
    paths: &KosterPaths,
    store: &mut AccountStore,
    account_id: Uuid,
    library_filename: &str,
    model: SkinModel,
) -> Result<Account> {
    let Some(lib_path) = library_skin_path(paths, library_filename) else {
        return Err(KosterError::InvalidConfig(format!(
            "Скин '{library_filename}' не найден в библиотеке"
        )));
    };
    let bytes = fs::read(&lib_path)?;
    validate_minecraft_skin_png(&bytes)?;

    let skins_dir = paths.skins_dir();
    fs::create_dir_all(&skins_dir)?;
    let acc_filename = format!("acc_{account_id}.png");
    write_bytes_atomic(&skins_dir.join(&acc_filename), &bytes)?;

    let updated = {
        let Some(acc) = store.get_mut(account_id) else {
            return Err(KosterError::AccountNotFound(account_id));
        };
        acc.skin_file = Some(acc_filename);
        acc.skin_model = model;
        acc.clone()
    };
    store.save(paths)?;
    Ok(updated)
}

/// Updates only the arm geometry model (`classic` / `slim`) of `account_id`.
pub fn set_account_skin_model(
    paths: &KosterPaths,
    store: &mut AccountStore,
    account_id: Uuid,
    model: SkinModel,
) -> Result<Account> {
    let updated = {
        let Some(acc) = store.get_mut(account_id) else {
            return Err(KosterError::AccountNotFound(account_id));
        };
        acc.skin_model = model;
        acc.clone()
    };
    store.save(paths)?;
    Ok(updated)
}

/// Clears any custom local skin attached to `account_id` and removes its active skin file.
pub fn clear_account_skin(
    paths: &KosterPaths,
    store: &mut AccountStore,
    account_id: Uuid,
) -> Result<Account> {
    let old_file = {
        let Some(acc) = store.get_mut(account_id) else {
            return Err(KosterError::AccountNotFound(account_id));
        };
        acc.skin_file.take()
    };
    store.save(paths)?;

    if let Some(fname) = old_file
        && is_safe_skin_filename(&fname)
    {
        let _ = fs::remove_file(paths.skins_dir().join(fname));
    }

    store
        .get(account_id)
        .cloned()
        .ok_or(KosterError::AccountNotFound(account_id))
}

/// Removes a saved skin from `<data_dir>/skins/library/`.
pub fn delete_library_skin(paths: &KosterPaths, filename: &str) -> Result<()> {
    let Some(path) = library_skin_path(paths, filename) else {
        return Err(KosterError::InvalidConfig(format!(
            "Некорректное имя файла скина '{filename}'"
        )));
    };
    fs::remove_file(path)?;
    Ok(())
}

/// Returns `true` if `CustomSkinLoader` appears to be installed in `<game_dir>/mods/`.
pub fn has_custom_skin_loader(game_dir: &Path) -> bool {
    let mods_dir = game_dir.join("mods");
    let Ok(entries) = fs::read_dir(&mods_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".jar") && name.contains("customskinloader") {
            return true;
        }
    }
    false
}

/// Returns `true` if an enabled `3D Skin Layers` mod JAR (`3dskinlayers` / `skinlayers3d`)
/// is present in `<game_dir>/mods/`, ignoring `.disabled` files.
pub fn has_3d_skin_layers(game_dir: &Path) -> bool {
    let mods_dir = game_dir.join("mods");
    let Ok(entries) = fs::read_dir(&mods_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if let Ok(ft) = entry.file_type()
            && !ft.is_file()
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".jar")
            && (name.contains("3dskinlayers") || name.contains("skinlayers3d"))
        {
            return true;
        }
    }
    false
}

/// Ensures `CustomSkinLoader.json` has `LocalSkin` first in `loadlist` (before `ElyByAPI` & `MojangAPI`).
fn ensure_csl_local_skin_config(game_dir: &Path) -> Result<()> {
    let csl_dir = game_dir.join("CustomSkinLoader");
    fs::create_dir_all(&csl_dir)?;
    let cfg_path = csl_dir.join("CustomSkinLoader.json");

    let local_entry = json!({
        "name": "LocalSkin",
        "type": "LocalSkin"
    });

    if cfg_path.is_file()
        && let Ok(bytes) = fs::read(&cfg_path)
        && let Ok(mut parsed) = serde_json::from_slice::<Value>(&bytes)
        && let Some(obj) = parsed.as_object_mut()
    {
        let loadlist = obj
            .entry("loadlist".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(arr) = loadlist.as_array_mut() {
            let has_local = arr.iter().any(|item| {
                item.get("type")
                    .and_then(|v| v.as_str())
                    .is_some_and(|t| t.eq_ignore_ascii_case("LocalSkin"))
            });
            if !has_local {
                arr.insert(0, local_entry);
                write_json_atomic(&cfg_path, &parsed)?;
            }
            return Ok(());
        }
    }

    let default_cfg = json!({
        "enable": true,
        "loadlist": [
            local_entry,
            {
                "name": "ElyBy",
                "type": "ElyByAPI"
            },
            {
                "name": "Mojang",
                "type": "MojangAPI"
            }
        ]
    });
    write_json_atomic(&cfg_path, &default_cfg)
}

/// Builds an in-memory Minecraft resource pack ZIP that overrides default player textures
/// across legacy (`<=1.19.2`) and modern (`1.19.3–26.4+`) versions.
fn build_vanilla_skin_pack_zip(skin_png: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

        let pack_meta = json!({
            "pack": {
                "pack_format": 34,
                "supported_formats": [1, 999],
                "min_format": 1,
                "max_format": 999,
                "description": "Koster Local Skin"
            }
        });
        let meta_bytes = serde_json::to_vec_pretty(&pack_meta)?;
        zip.start_file("pack.mcmeta", opts)
            .map_err(|e| KosterError::ArchiveError(e.to_string()))?;
        zip.write_all(&meta_bytes)?;

        // Legacy <= 1.19.2 paths
        for legacy in [
            "assets/minecraft/textures/entity/steve.png",
            "assets/minecraft/textures/entity/alex.png",
        ] {
            zip.start_file(legacy, opts)
                .map_err(|e| KosterError::ArchiveError(e.to_string()))?;
            zip.write_all(skin_png)?;
        }

        // Modern 1.19.3+ (through 26.4+) wide & slim default skins
        for variant in ["wide", "slim"] {
            for name in MODERN_DEFAULT_SKIN_NAMES {
                let entry_path = format!("assets/minecraft/textures/entity/player/{variant}/{name}.png");
                zip.start_file(entry_path, opts)
                    .map_err(|e| KosterError::ArchiveError(e.to_string()))?;
                zip.write_all(skin_png)?;
            }
        }

        zip.finish()
            .map_err(|e| KosterError::ArchiveError(e.to_string()))?;
    }
    Ok(buf.into_inner())
}

/// Adds or removes `"file/koster-local-skin.zip"` in `<game_dir>/options.txt`'s `resourcePacks:[...]` list.
fn update_options_resource_packs(game_dir: &Path, enable_koster_pack: bool) -> Result<()> {
    let options_path = game_dir.join("options.txt");
    let quoted_entry = format!("\"{KOSTER_SKIN_PACK_ENTRY}\"");

    if !options_path.is_file() {
        if !enable_koster_pack {
            return Ok(());
        }
        let content = format!("resourcePacks:[\"vanilla\",{quoted_entry}]\n");
        return write_bytes_atomic(&options_path, content.as_bytes());
    }

    let raw = fs::read_to_string(&options_path)?;
    let mut lines: Vec<String> = raw.lines().map(ToString::to_string).collect();
    let mut found = false;
    let mut changed = false;

    for line in &mut lines {
        if let Some(rest) = line.strip_prefix("resourcePacks:") {
            found = true;
            let trimmed = rest.trim();
            if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let mut items: Vec<String> = inner
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let had = items.iter().any(|s| s == &quoted_entry);
                if enable_koster_pack && !had {
                    if items.is_empty() {
                        items.push("\"vanilla\"".to_string());
                    }
                    items.push(quoted_entry.clone());
                    *line = format!("resourcePacks:[{}]", items.join(","));
                    changed = true;
                } else if !enable_koster_pack && had {
                    items.retain(|s| s != &quoted_entry);
                    *line = format!("resourcePacks:[{}]", items.join(","));
                    changed = true;
                }
            }
            break;
        }
    }

    if !found && enable_koster_pack {
        lines.push(format!("resourcePacks:[\"vanilla\",{quoted_entry}]"));
        changed = true;
    }

    if changed {
        let mut out = lines.join("\n");
        out.push('\n');
        write_bytes_atomic(&options_path, out.as_bytes())?;
    }

    Ok(())
}

fn cleanup_vanilla_skin_pack(game_dir: &Path) {
    let pack_path = game_dir
        .join("resourcepacks")
        .join(KOSTER_SKIN_PACK_FILENAME);
    if pack_path.is_file() {
        let _ = fs::remove_file(&pack_path);
    }
    if let Err(err) = update_options_resource_packs(game_dir, false) {
        warn!(error = %err, "Failed to clean up Koster skin resource pack from options.txt");
    }
}

/// Synchronizes `account`'s local custom skin (if any) into `game_dir` right before Minecraft starts.
///
/// - When `CustomSkinLoader` is installed in `game/mods/`, writes the skin to
///   `CustomSkinLoader/LocalSkin/skins/{username}.png` so ONLY this player gets the local skin
///   while everyone else keeps their Ely.by / Mojang skins.
/// - Otherwise (including pure Vanilla), generates a compact auto-managed resource pack
///   `resourcepacks/koster-local-skin.zip` and enables it in `options.txt`.
/// - When `account` has no local skin configured, cleanly removes any previously generated skin pack.
pub fn sync_local_skin_for_launch(
    paths: &KosterPaths,
    game_dir: &Path,
    account: &Account,
) -> Result<AppliedSkinMode> {
    let Some(skin_path) = account_skin_path(paths, account) else {
        cleanup_vanilla_skin_pack(game_dir);
        let csl_skin = game_dir
            .join("CustomSkinLoader")
            .join("LocalSkin")
            .join("skins")
            .join(format!("{}.png", account.username));
        if csl_skin.is_file() {
            let _ = fs::remove_file(&csl_skin);
        }
        return Ok(AppliedSkinMode::None);
    };

    let bytes = fs::read(&skin_path)?;
    validate_minecraft_skin_png(&bytes)?;

    if has_custom_skin_loader(game_dir) {
        let csl_skins_dir = game_dir
            .join("CustomSkinLoader")
            .join("LocalSkin")
            .join("skins");
        fs::create_dir_all(&csl_skins_dir)?;
        let dest = csl_skins_dir.join(format!("{}.png", account.username));
        write_bytes_atomic(&dest, &bytes)?;
        ensure_csl_local_skin_config(game_dir)?;
        cleanup_vanilla_skin_pack(game_dir);
        return Ok(AppliedSkinMode::CustomSkinLoader);
    }

    let rp_dir = game_dir.join("resourcepacks");
    fs::create_dir_all(&rp_dir)?;
    let zip_bytes = build_vanilla_skin_pack_zip(&bytes)?;
    write_bytes_atomic(&rp_dir.join(KOSTER_SKIN_PACK_FILENAME), &zip_bytes)?;
    update_options_resource_packs(game_dir, true)?;
    Ok(AppliedSkinMode::VanillaResourcePack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn make_fake_png(width: u32, height: u32, extra_byte: u8) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(PNG_SIGNATURE);
        bytes.extend_from_slice(&13u32.to_be_bytes()); // IHDR length
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0, extra_byte, 0, 0]);
        bytes
    }

    #[test]
    fn validates_minecraft_skin_dimensions_and_rejects_invalid_files() {
        assert_eq!(
            validate_minecraft_skin_png(&make_fake_png(64, 64, 1)).unwrap(),
            (64, 64)
        );
        assert_eq!(
            validate_minecraft_skin_png(&make_fake_png(64, 32, 1)).unwrap(),
            (64, 32)
        );
        assert_eq!(
            validate_minecraft_skin_png(&make_fake_png(128, 128, 1)).unwrap(),
            (128, 128)
        );

        // Wallpaper dimensions rejected
        assert!(validate_minecraft_skin_png(&make_fake_png(1920, 1080, 1)).is_err());
        // Non-PNG rejected
        assert!(validate_minecraft_skin_png(b"not a png file at all").is_err());
        // Path traversal rejected
        assert!(!is_safe_skin_filename("../evil.png"));
        assert!(!is_safe_skin_filename("sub/skin.png"));
        assert!(!is_safe_skin_filename("skin.jpg"));
        assert!(is_safe_skin_filename("my_skin.png"));
    }

    #[test]
    fn skin_crud_library_dedup_and_in_game_sync_work_end_to_end() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let mut store = AccountStore::default();
        let acc_id = store.add_offline("AlexTest").unwrap().id;
        store.save(&paths).unwrap();

        let src_skin = tmp.path().join("knight_skin.png");
        fs::write(&src_skin, make_fake_png(64, 64, 7)).unwrap();

        let (acc, lib_name) =
            set_account_skin_from_file(&paths, &mut store, acc_id, &src_skin, SkinModel::Slim)
                .unwrap();
        assert_eq!(acc.skin_model, SkinModel::Slim);
        assert!(acc.skin_file.is_some());
        assert_eq!(lib_name, "knight_skin.png");

        // Uploading identical skin again deduplicates in library
        let (_acc2, lib_name2) =
            set_account_skin_from_file(&paths, &mut store, acc_id, &src_skin, SkinModel::Classic)
                .unwrap();
        assert_eq!(lib_name2, "knight_skin.png");
        assert_eq!(list_library_skins(&paths).unwrap().len(), 1);

        // Sync to Vanilla game dir creates resource pack + enables in options.txt
        let game_dir = tmp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();
        let mode = sync_local_skin_for_launch(&paths, &game_dir, &acc).unwrap();
        assert_eq!(mode, AppliedSkinMode::VanillaResourcePack);
        assert!(
            game_dir
                .join("resourcepacks")
                .join(KOSTER_SKIN_PACK_FILENAME)
                .is_file()
        );
        let opts = fs::read_to_string(game_dir.join("options.txt")).unwrap();
        assert!(opts.contains("file/koster-local-skin.zip"));

        // If CustomSkinLoader is installed in game/mods, switches cleanly to LocalSkin & removes pack
        fs::create_dir_all(game_dir.join("mods")).unwrap();
        fs::write(
            game_dir.join("mods").join("CustomSkinLoader_Fabric-14.20.jar"),
            b"fakejar",
        )
        .unwrap();
        let mode_csl = sync_local_skin_for_launch(&paths, &game_dir, &acc).unwrap();
        assert_eq!(mode_csl, AppliedSkinMode::CustomSkinLoader);
        assert!(
            game_dir
                .join("CustomSkinLoader")
                .join("LocalSkin")
                .join("skins")
                .join("AlexTest.png")
                .is_file()
        );
        assert!(
            !game_dir
                .join("resourcepacks")
                .join(KOSTER_SKIN_PACK_FILENAME)
                .exists()
        );
        let opts_after_csl = fs::read_to_string(game_dir.join("options.txt")).unwrap();
        assert!(!opts_after_csl.contains("file/koster-local-skin.zip"));

        // Clearing skin removes active file and resets account
        let cleared = clear_account_skin(&paths, &mut store, acc_id).unwrap();
        assert!(cleared.skin_file.is_none());
        let mode_none = sync_local_skin_for_launch(&paths, &game_dir, &cleared).unwrap();
        assert_eq!(mode_none, AppliedSkinMode::None);
        assert!(
            !game_dir
                .join("CustomSkinLoader")
                .join("LocalSkin")
                .join("skins")
                .join("AlexTest.png")
                .exists()
        );

        // Library still keeps the skin for re-selection, and delete removes it
        let reselected = select_account_skin_from_library(
            &paths,
            &mut store,
            acc_id,
            &lib_name,
            SkinModel::Classic,
        )
        .unwrap();
        assert!(reselected.skin_file.is_some());
        delete_library_skin(&paths, &lib_name).unwrap();
        assert!(list_library_skins(&paths).unwrap().is_empty());
    }

    #[test]
    fn has_3d_skin_layers_detects_enabled_jar_and_ignores_disabled() {
        let tmp = tempdir().unwrap();
        let game_dir = tmp.path().join("game");
        let mods_dir = game_dir.join("mods");
        fs::create_dir_all(&mods_dir).unwrap();

        assert!(!has_3d_skin_layers(&game_dir));

        // Disabled file must be ignored
        let disabled = mods_dir.join("skinlayers3d-fabric-1.7.4-mc1.21.4.jar.disabled");
        fs::write(&disabled, b"jar").unwrap();
        assert!(!has_3d_skin_layers(&game_dir));

        // Enabled `skinlayers3d-*.jar` is detected
        let enabled_a = mods_dir.join("skinlayers3d-fabric-1.7.4-mc1.21.4.jar");
        fs::write(&enabled_a, b"jar").unwrap();
        assert!(has_3d_skin_layers(&game_dir));

        // Enabled `3dskinlayers-*.jar` is also detected
        fs::remove_file(&enabled_a).unwrap();
        assert!(!has_3d_skin_layers(&game_dir));
        let enabled_b = mods_dir.join("3dskinlayers-neoforge-1.8.0.jar");
        fs::write(&enabled_b, b"jar").unwrap();
        assert!(has_3d_skin_layers(&game_dir));
    }

    #[test]
    fn bytes_skin_library_matching_and_recent_download_pickup_work() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let mut store = AccountStore::default();
        let acc_id = store.add_offline("ElyTester").unwrap().id;
        store.save(&paths).unwrap();

        let skin_a = make_fake_png(64, 64, 11);
        let entry = save_skin_bytes_to_library(&paths, "ely_SQU", &skin_a).unwrap();
        assert_eq!(entry.filename, "ely_SQU.png");
        assert_eq!(entry.width, 64);
        assert_eq!(entry.height, 64);

        // Deduplicates identical bytes even with a different hint
        let dup = save_skin_bytes_to_library(&paths, "other_name", &skin_a).unwrap();
        assert_eq!(dup.filename, "ely_SQU.png");

        // Equipping from bytes matches library entry by SHA-256
        let (acc, lib_name) = set_account_skin_from_bytes(
            &paths,
            &mut store,
            acc_id,
            "ely_SQU",
            &skin_a,
            SkinModel::Slim,
        )
        .unwrap();
        assert_eq!(lib_name, "ely_SQU.png");
        assert_eq!(
            matching_library_skin_for_account(&paths, &acc).as_deref(),
            Some("ely_SQU.png")
        );

        // Recent download pickup finds valid 64x64 skin and ignores non-skin 1920x1080 PNG
        let dl_dir = tmp.path().join("Downloads");
        fs::create_dir_all(&dl_dir).unwrap();
        fs::write(dl_dir.join("screenshot.png"), make_fake_png(1920, 1080, 1)).unwrap();
        fs::write(dl_dir.join("notes.txt"), b"hello").unwrap();
        assert!(find_recent_downloaded_skin_png(std::slice::from_ref(&dl_dir), 600).is_none());

        let valid_skin = dl_dir.join("cool_ely_skin.png");
        fs::write(&valid_skin, make_fake_png(64, 64, 42)).unwrap();
        assert_eq!(
            find_recent_downloaded_skin_png(std::slice::from_ref(&dl_dir), 600),
            Some(valid_skin)
        );
    }
}
