use std::fs;
use std::path::{Component, Path, PathBuf};

use koster_core::{
    AccountStore, AppConfig, account_skin_path, global_background_path, library_skin_path,
    validate_instance_id,
};
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Manager, UriSchemeContext};
use uuid::Uuid;

use crate::state::AppState;

/// Strict allowlisted handler for the custom `koster://` URI scheme.
///
/// Permitted routes ONLY (zero arbitrary filesystem access):
/// - `/instance-icon/{instance_id}`
/// - `/instance-bg/{instance_id}`
/// - `/global-bg`
/// - `/world-icon/{instance_id}/{world_folder}`
/// - `/cached-image/{sha256_hex}`
/// - `/account-skin/{account_id}`
/// - `/library-skin/{filename}`
pub fn handle_koster_protocol(
    ctx: UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let app = ctx.app_handle();
    let raw_path = request.uri().path();
    let decoded_path = percent_decode_utf8(raw_path);
    let segments: Vec<&str> = decoded_path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    let Some(state) = app.try_state::<AppState>() else {
        return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
    };

    let (resolved, immutable): (Option<PathBuf>, bool) = match segments.as_slice() {
        ["instance-icon", instance_id] => (resolve_instance_icon(&state, instance_id), false),
        ["instance-bg", instance_id] => (resolve_instance_bg(&state, instance_id), false),
        ["global-bg"] => (resolve_global_bg(app, &state), false),
        ["world-icon", instance_id, world_folder] => (
            resolve_world_icon(&state, instance_id, world_folder),
            false,
        ),
        ["cached-image", sha256_hex] => (resolve_cached_image(&state, sha256_hex), true),
        ["account-skin", account_id] => (resolve_account_skin(&state, account_id), false),
        ["library-skin", filename] => (resolve_library_skin(&state, filename), false),
        _ => (None, false),
    };

    let Some(file_path) = resolved else {
        return empty_response(StatusCode::NOT_FOUND);
    };

    let Ok(bytes) = fs::read(&file_path) else {
        return empty_response(StatusCode::NOT_FOUND);
    };

    let mime = detect_image_mime(&bytes, &file_path);
    let cache_control = if immutable {
        "public, max-age=604800, immutable"
    } else {
        "no-cache"
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache_control)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn resolve_instance_icon(state: &AppState, instance_id: &str) -> Option<PathBuf> {
    validate_instance_id(instance_id).ok()?;
    let cfg = state.instance_manager.get(instance_id).ok()?;
    state.instance_manager.icon_path(&cfg)
}

fn resolve_instance_bg(state: &AppState, instance_id: &str) -> Option<PathBuf> {
    validate_instance_id(instance_id).ok()?;
    let cfg = state.instance_manager.get(instance_id).ok()?;
    state.instance_manager.background_path(&cfg)
}

fn resolve_global_bg(_app: &AppHandle, state: &AppState) -> Option<PathBuf> {
    if let Ok(cfg) = state.config.try_read() {
        return global_background_path(&state.paths, &cfg);
    }
    let cfg = AppConfig::load(&state.paths).ok()?;
    global_background_path(&state.paths, &cfg)
}

fn resolve_world_icon(state: &AppState, instance_id: &str, world_folder: &str) -> Option<PathBuf> {
    validate_instance_id(instance_id).ok()?;
    if !is_safe_single_segment(world_folder) {
        return None;
    }
    let game_dir = state.instance_manager.game_dir(instance_id).ok()?;
    let icon = game_dir.join("saves").join(world_folder).join("icon.png");
    icon.is_file().then_some(icon)
}

fn resolve_cached_image(state: &AppState, sha256_hex: &str) -> Option<PathBuf> {
    if sha256_hex.len() != 64 || !sha256_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let lower = sha256_hex.to_ascii_lowercase();
    let path = state.paths.cache_dir().join("icons").join(format!("{lower}.bin"));
    path.is_file().then_some(path)
}

fn resolve_account_skin(state: &AppState, account_id: &str) -> Option<PathBuf> {
    let id = Uuid::parse_str(account_id.trim()).ok()?;
    if let Ok(store) = state.accounts.try_read() {
        let acc = store.get(id)?;
        return account_skin_path(&state.paths, acc);
    }
    let store = AccountStore::load(&state.paths).ok()?;
    let acc = store.get(id)?;
    account_skin_path(&state.paths, acc)
}

fn resolve_library_skin(state: &AppState, filename: &str) -> Option<PathBuf> {
    library_skin_path(&state.paths, filename)
}

fn is_safe_single_segment(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains("..")
    {
        return false;
    }
    let mut comps = Path::new(trimmed).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn detect_image_mime(bytes: &[u8], path: &Path) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis")
    {
        return "image/avif";
    }
    let trimmed = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|idx| &bytes[idx..])
        .unwrap_or(&[]);
    if trimmed.starts_with(b"<svg") || trimmed.starts_with(b"<?xml") {
        return "image/svg+xml";
    }

    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("avif") => "image/avif",
        _ => "application/octet-stream",
    }
}

fn empty_response(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}
