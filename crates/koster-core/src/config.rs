use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{KosterError, Result};
use crate::fs_util::{write_bytes_atomic, write_json_atomic_private};
use crate::paths::KosterPaths;

pub const DEFAULT_MEMORY_MB: u32 = 4096;
pub const DEFAULT_MAX_CONCURRENT_DOWNLOADS: usize = 8;
/// Maximum allowed custom background image size (16 MiB).
pub const MAX_BACKGROUND_BYTES: usize = 16 * 1024 * 1024;
pub const ALLOWED_BACKGROUND_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "avif"];

/// Supported proxy configurations for outbound network requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProxyConfig {
    #[default]
    None,
    System,
    Custom {
        url: String,
    },
}

impl ProxyConfig {
    /// Validates proxy URL scheme when [`ProxyConfig::Custom`] is selected.
    pub fn validate(&self) -> Result<()> {
        if let Self::Custom { url } = self {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                return Err(KosterError::InvalidConfig(
                    "Custom proxy URL cannot be empty".to_string(),
                ));
            }

            let lower = trimmed.to_ascii_lowercase();
            let valid_scheme = lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("socks5://")
                || lower.starts_with("socks5h://");

            if !valid_scheme {
                return Err(KosterError::InvalidConfig(format!(
                    "Unsupported proxy scheme in '{trimmed}' (expected http://, https://, socks5://, or socks5h://)"
                )));
            }
        }
        Ok(())
    }
}

/// Optional base URL overrides for upstream services.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorConfig {
    pub mojang_meta: Option<String>,
    pub mojang_assets: Option<String>,
    pub mojang_libraries: Option<String>,
    pub modrinth_api: Option<String>,
    pub modrinth_cdn: Option<String>,
    pub curseforge_api: Option<String>,
    pub adoptium_api: Option<String>,
}

impl MirrorConfig {
    /// Validates that every configured mirror URL starts with `http://` or `https://`
    /// and contains a non-empty host.
    pub fn validate(&self) -> Result<()> {
        let fields = [
            ("mojang_meta", &self.mojang_meta),
            ("mojang_assets", &self.mojang_assets),
            ("mojang_libraries", &self.mojang_libraries),
            ("modrinth_api", &self.modrinth_api),
            ("modrinth_cdn", &self.modrinth_cdn),
            ("curseforge_api", &self.curseforge_api),
            ("adoptium_api", &self.adoptium_api),
        ];

        for (name, value) in fields {
            if let Some(raw) = value {
                validate_http_base_url(name, raw)?;
            }
        }
        Ok(())
    }
}

fn validate_http_base_url(field: &str, raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(KosterError::InvalidConfig(format!(
            "Mirror URL for '{field}' cannot be empty"
        )));
    }

    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        return Err(KosterError::InvalidConfig(format!(
            "Mirror URL for '{field}' ('{trimmed}') must start with http:// or https://"
        )));
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };

    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(KosterError::InvalidConfig(format!(
            "Mirror URL for '{field}' ('{trimmed}') must contain a non-empty host"
        )));
    }

    Ok(())
}

fn default_true() -> bool {
    true
}

/// Global background appearance settings for Koster 2.0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundConfig {
    /// `"campfire-night"` (default), `"dark-minimal"`, or `"custom"`.
    pub preset: String,
    /// Filename inside `<data_dir>/backgrounds/` (e.g. `"global.jpg"`).
    pub custom_file: Option<String>,
    /// Backdrop dark overlay `0..=85` (default: `22`).
    pub dim_percent: u8,
    /// Backdrop blur in px `0..=24` (default: `0`).
    pub blur_px: u8,
    /// Subtle rising CSS campfire ember particles (auto-paused when game runs / hidden).
    pub show_embers: bool,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            preset: "campfire-night".to_string(),
            custom_file: None,
            dim_percent: 22,
            blur_px: 0,
            show_embers: true,
        }
    }
}

impl BackgroundConfig {
    pub fn validate(&self) -> Result<()> {
        if self.dim_percent > 85 {
            return Err(KosterError::InvalidConfig(
                "background.dim_percent must be between 0 and 85".to_string(),
            ));
        }
        if self.blur_px > 24 {
            return Err(KosterError::InvalidConfig(
                "background.blur_px must be between 0 and 24".to_string(),
            ));
        }
        if let Some(fname) = self.custom_file.as_deref()
            && !is_safe_background_filename(fname)
        {
            return Err(KosterError::InvalidConfig(format!(
                "Invalid background custom filename '{fname}'"
            )));
        }
        Ok(())
    }
}

pub(crate) fn is_safe_background_filename(fname: &str) -> bool {
    let trimmed = fname.trim();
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

pub(crate) fn normalize_background_extension(raw_ext: &str) -> Result<String> {
    let lower = raw_ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if ALLOWED_BACKGROUND_EXTS.contains(&lower.as_str()) {
        Ok(lower)
    } else {
        Err(KosterError::InvalidConfig(format!(
            "Неподдерживаемый формат фона '.{lower}' (допустимы: png, jpg, jpeg, webp, gif, avif)"
        )))
    }
}

/// Validates and copies a custom global background image (`<= 16 MiB`) into `<data_dir>/backgrounds/global.<ext>`,
/// removing any stale `global.*` files. Returns the saved filename (e.g. `"global.jpg"`).
pub fn set_global_background(paths: &KosterPaths, source_path: &Path) -> Result<String> {
    let raw_ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or_else(|| {
            KosterError::InvalidConfig("Не удалось определить расширение файла фона".to_string())
        })?;
    let norm_ext = normalize_background_extension(raw_ext)?;

    let meta = fs::metadata(source_path)?;
    if !meta.is_file() {
        return Err(KosterError::InvalidConfig(
            "Выбранный путь фона не является файлом".to_string(),
        ));
    }
    if meta.len() == 0 || meta.len() > MAX_BACKGROUND_BYTES as u64 {
        return Err(KosterError::InvalidConfig(format!(
            "Размер фонового изображения должен быть от 1 байта до {} МБ",
            MAX_BACKGROUND_BYTES / (1024 * 1024)
        )));
    }

    let bytes = fs::read(source_path)?;
    if bytes.is_empty() || bytes.len() > MAX_BACKGROUND_BYTES {
        return Err(KosterError::InvalidConfig(format!(
            "Размер фонового изображения должен быть от 1 байта до {} МБ",
            MAX_BACKGROUND_BYTES / (1024 * 1024)
        )));
    }

    let bg_dir = paths.backgrounds_dir();
    fs::create_dir_all(&bg_dir)?;

    let new_filename = format!("global.{norm_ext}");
    let new_path = bg_dir.join(&new_filename);
    write_bytes_atomic(&new_path, &bytes)?;

    // Clean up any stale `global.*` background files with other extensions
    if let Ok(entries) = fs::read_dir(&bg_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("global.") && name != new_filename {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    Ok(new_filename)
}

/// Removes any custom global background file on disk and resets `cfg.background.custom_file`
/// (switching `preset` back to `"campfire-night"` if it was `"custom"`).
pub fn clear_global_background(paths: &KosterPaths, cfg: &mut AppConfig) -> Result<()> {
    if let Some(existing) = global_background_path(paths, cfg) {
        let _ = fs::remove_file(existing);
    }
    let bg_dir = paths.backgrounds_dir();
    if let Ok(entries) = fs::read_dir(&bg_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("global.") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    cfg.background.custom_file = None;
    if cfg.background.preset == "custom" {
        cfg.background.preset = "campfire-night".to_string();
    }
    Ok(())
}

/// Returns the validated path to the custom global background image if configured and present on disk.
pub fn global_background_path(paths: &KosterPaths, cfg: &AppConfig) -> Option<PathBuf> {
    let fname = cfg.background.custom_file.as_deref()?.trim();
    if !is_safe_background_filename(fname) {
        return None;
    }
    let path = paths.backgrounds_dir().join(fname);
    path.is_file().then_some(path)
}

/// Global Koster launcher configuration persisted as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub default_memory_mb: u32,
    pub max_concurrent_downloads: usize,
    pub proxy: ProxyConfig,
    pub mirrors: MirrorConfig,
    pub curseforge_api_key: Option<String>,
    #[serde(default)]
    pub microsoft_client_id: Option<String>,
    pub last_selected_instance: Option<String>,
    pub active_account_id: Option<Uuid>,
    pub auto_optimize_new_instances: bool,
    #[serde(default = "default_true")]
    pub auto_translate_ru: bool,
    #[serde(default)]
    pub background: BackgroundConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_memory_mb: DEFAULT_MEMORY_MB,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_DOWNLOADS,
            proxy: ProxyConfig::None,
            mirrors: MirrorConfig::default(),
            curseforge_api_key: None,
            microsoft_client_id: None,
            last_selected_instance: None,
            active_account_id: None,
            auto_optimize_new_instances: true,
            auto_translate_ru: true,
            background: BackgroundConfig::default(),
        }
    }
}

impl AppConfig {
    /// Validates invariants of the configuration before saving or applying.
    pub fn validate(&self) -> Result<()> {
        if self.default_memory_mb < 512 {
            return Err(KosterError::InvalidConfig(
                "default_memory_mb must be at least 512 MB".to_string(),
            ));
        }
        if self.max_concurrent_downloads == 0 {
            return Err(KosterError::InvalidConfig(
                "max_concurrent_downloads must be at least 1".to_string(),
            ));
        }
        self.proxy.validate()?;
        self.mirrors.validate()?;
        self.background.validate()?;
        Ok(())
    }

    /// Loads configuration from disk, returning [`AppConfig::default()`] if no file exists yet.
    pub fn load(paths: &KosterPaths) -> Result<Self> {
        let path = paths.config_file();
        match fs::read(&path) {
            Ok(bytes) => {
                let config: Self = serde_json::from_slice(&bytes)?;
                Ok(config)
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    /// Persists configuration atomically to disk with private permissions (`0o600` on Unix).
    pub fn save(&self, paths: &KosterPaths) -> Result<()> {
        self.validate()?;
        write_json_atomic_private(&paths.config_file(), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn load_returns_default_when_missing() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());

        let cfg = AppConfig::load(&paths).unwrap();
        assert_eq!(cfg, AppConfig::default());
        assert_eq!(cfg.default_memory_mb, 4096);
        assert_eq!(cfg.max_concurrent_downloads, 8);
    }

    #[test]
    fn save_and_reload_roundtrip() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let account_id = Uuid::new_v4();

        let original = AppConfig {
            default_memory_mb: 6144,
            max_concurrent_downloads: 12,
            proxy: ProxyConfig::Custom {
                url: "socks5h://127.0.0.1:1080".to_string(),
            },
            mirrors: MirrorConfig {
                mojang_meta: Some("https://mirror.example.org/meta".to_string()),
                ..MirrorConfig::default()
            },
            curseforge_api_key: Some("secret-key-123".to_string()),
            microsoft_client_id: Some("azure-app-id-456".to_string()),
            last_selected_instance: Some("survival-1-21".to_string()),
            active_account_id: Some(account_id),
            auto_optimize_new_instances: false,
            auto_translate_ru: false,
            background: BackgroundConfig {
                preset: "custom".to_string(),
                custom_file: Some("global.jpg".to_string()),
                dim_percent: 35,
                blur_px: 4,
                show_embers: false,
            },
        };

        original.save(&paths).unwrap();
        let loaded = AppConfig::load(&paths).unwrap();
        assert_eq!(loaded, original);
    }

    #[test]
    fn global_background_set_clear_and_size_limit() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();

        let src_jpg = tmp.path().join("wallpaper.jpg");
        fs::write(&src_jpg, b"fake-jpeg-bytes").unwrap();
        let fname = set_global_background(&paths, &src_jpg).unwrap();
        assert_eq!(fname, "global.jpg");

        let mut cfg = AppConfig::default();
        cfg.background.preset = "custom".to_string();
        cfg.background.custom_file = Some(fname);
        let resolved = global_background_path(&paths, &cfg).unwrap();
        assert!(resolved.is_file());
        assert_eq!(fs::read(&resolved).unwrap(), b"fake-jpeg-bytes");

        // Replacing with .png cleans up stale global.jpg
        let src_png = tmp.path().join("wallpaper.png");
        fs::write(&src_png, b"fake-png-bytes").unwrap();
        let fname2 = set_global_background(&paths, &src_png).unwrap();
        assert_eq!(fname2, "global.png");
        assert!(!paths.backgrounds_dir().join("global.jpg").exists());
        assert!(paths.backgrounds_dir().join("global.png").is_file());

        // Path traversal rejected in config validation & resolver
        let mut bad_cfg = AppConfig::default();
        bad_cfg.background.custom_file = Some("../secret.png".to_string());
        assert!(bad_cfg.validate().is_err());
        assert!(global_background_path(&paths, &bad_cfg).is_none());

        // Oversized (> 16 MiB) rejected
        let huge = tmp.path().join("huge.jpg");
        let file = fs::File::create(&huge).unwrap();
        file.set_len((MAX_BACKGROUND_BYTES as u64) + 1).unwrap();
        assert!(set_global_background(&paths, &huge).is_err());

        // Disallowed extension rejected
        let bad_ext = tmp.path().join("script.exe");
        fs::write(&bad_ext, b"nope").unwrap();
        assert!(set_global_background(&paths, &bad_ext).is_err());

        // Clear removes file and resets preset to campfire-night
        cfg.background.custom_file = Some(fname2);
        clear_global_background(&paths, &mut cfg).unwrap();
        assert!(cfg.background.custom_file.is_none());
        assert_eq!(cfg.background.preset, "campfire-night");
        assert!(!paths.backgrounds_dir().join("global.png").exists());
    }

    #[test]
    fn load_partial_legacy_json_uses_serde_defaults() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());

        // Simulate an older/partial config file missing most fields
        let legacy_json = r#"{
            "default_memory_mb": 2048,
            "mirrors": {
                "modrinth_api": "https://modrinth.mirror.local"
            }
        }"#;
        fs::write(paths.config_file(), legacy_json).unwrap();

        let loaded = AppConfig::load(&paths).unwrap();
        assert_eq!(loaded.default_memory_mb, 2048);
        assert_eq!(loaded.max_concurrent_downloads, 8);
        assert_eq!(loaded.proxy, ProxyConfig::None);
        assert_eq!(
            loaded.mirrors.modrinth_api.as_deref(),
            Some("https://modrinth.mirror.local")
        );
        assert_eq!(loaded.mirrors.mojang_meta, None);
        assert_eq!(loaded.curseforge_api_key, None);
        assert_eq!(loaded.active_account_id, None);
        assert!(loaded.auto_translate_ru);
    }

    #[test]
    fn custom_proxy_validation_rejects_bad_schemes() {
        let bad = ProxyConfig::Custom {
            url: "ftp://127.0.0.1:21".to_string(),
        };
        assert!(bad.validate().is_err());

        let good = ProxyConfig::Custom {
            url: "socks5://127.0.0.1:1080".to_string(),
        };
        assert!(good.validate().is_ok());
    }

    #[test]
    fn mirror_config_validation_checks_scheme_and_host() {
        let valid = MirrorConfig {
            mojang_meta: Some("https://mirror.example.org/meta".to_string()),
            mojang_assets: Some("http://127.0.0.1:8080/assets".to_string()),
            mojang_libraries: Some("http://[::1]:9000/libs".to_string()),
            modrinth_api: None,
            modrinth_cdn: Some("https://cdn-mirror.example.org".to_string()),
            curseforge_api: None,
            adoptium_api: Some("  https://adoptium.mirror.local  ".to_string()),
        };
        assert!(valid.validate().is_ok());

        let bad_cdn = MirrorConfig {
            modrinth_cdn: Some("ftp://bad-cdn.example.org".to_string()),
            ..MirrorConfig::default()
        };
        assert!(bad_cdn.validate().is_err());

        let invalid_cases = [
            "mirror.example.org",
            "ftp://mirror.example.org",
            "https://",
            "http:///path-only",
            "https://:8080/no-host",
            "   ",
            "https://bad host.example.org",
        ];

        for bad in invalid_cases {
            let cfg = MirrorConfig {
                mojang_meta: Some(bad.to_string()),
                ..MirrorConfig::default()
            };
            assert!(
                cfg.validate().is_err(),
                "Expected mirror URL '{bad}' to fail validation"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn config_save_uses_private_0600_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        AppConfig::default().save(&paths).unwrap();

        let mode = fs::metadata(paths.config_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}
