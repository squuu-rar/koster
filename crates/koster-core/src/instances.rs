use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::config::{
    MAX_BACKGROUND_BYTES, is_safe_background_filename, normalize_background_extension,
};
use crate::error::{KosterError, Result};
use crate::fs_util::{copy_dir_recursive, write_bytes_atomic, write_json_atomic};
use crate::paths::KosterPaths;

const INSTANCE_CONFIG_FILE: &str = "instance.json";
const MAX_SLUG_LEN: usize = 64;
/// Maximum allowed custom instance icon size (4 MiB).
pub const MAX_INSTANCE_ICON_BYTES: usize = 4 * 1024 * 1024;
/// Maximum allowed per-instance custom background image size (16 MiB).
pub const MAX_INSTANCE_BACKGROUND_BYTES: usize = MAX_BACKGROUND_BYTES;
const ALLOWED_ICON_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

const GAME_SUBDIRS: [&str; 5] = [
    "mods",
    "config",
    "saves",
    "resourcepacks",
    "shaderpacks",
];

const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Mod loader configured for a Minecraft instance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModLoader {
    #[default]
    Vanilla,
    Fabric {
        version: String,
    },
    Forge {
        version: String,
    },
    NeoForge {
        version: String,
    },
}

impl ModLoader {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric { .. } => "Fabric",
            Self::Forge { .. } => "Forge",
            Self::NeoForge { .. } => "NeoForge",
        }
    }

    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Vanilla => None,
            Self::Fabric { version } | Self::Forge { version } | Self::NeoForge { version } => {
                Some(version.as_str())
            }
        }
    }
}

impl fmt::Display for ModLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vanilla => write!(f, "Vanilla"),
            Self::Fabric { version } => {
                if version.is_empty() {
                    write!(f, "Fabric")
                } else {
                    write!(f, "Fabric {version}")
                }
            }
            Self::Forge { version } => {
                if version.is_empty() {
                    write!(f, "Forge")
                } else {
                    write!(f, "Forge {version}")
                }
            }
            Self::NeoForge { version } => {
                if version.is_empty() {
                    write!(f, "NeoForge")
                } else {
                    write!(f, "NeoForge {version}")
                }
            }
        }
    }
}

/// Persistent configuration of a single Minecraft instance (`instance.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstanceConfig {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub memory_mb: Option<u32>,
    pub java_path: Option<PathBuf>,
    pub jvm_args: Vec<String>,
    pub prefer_discrete_gpu: bool,
    pub icon_file: Option<String>,
    pub background_file: Option<String>,
    pub created_at_unix: u64,
    pub last_played_unix: Option<u64>,
}

fn is_windows_reserved(slug: &str) -> bool {
    WINDOWS_RESERVED_NAMES.contains(&slug)
}

fn transliterate_cyrillic(ch: char) -> Option<&'static str> {
    match ch {
        'а' | 'А' => Some("a"),
        'б' | 'Б' => Some("b"),
        'в' | 'В' => Some("v"),
        'г' | 'Г' | 'ґ' | 'Ґ' => Some("g"),
        'д' | 'Д' => Some("d"),
        'е' | 'Е' | 'э' | 'Э' => Some("e"),
        'ё' | 'Ё' => Some("yo"),
        'ж' | 'Ж' => Some("zh"),
        'з' | 'З' => Some("z"),
        'и' | 'И' | 'і' | 'І' => Some("i"),
        'й' | 'Й' | 'ы' | 'Ы' => Some("y"),
        'ї' | 'Ї' => Some("yi"),
        'є' | 'Є' => Some("ye"),
        'к' | 'К' => Some("k"),
        'л' | 'Л' => Some("l"),
        'м' | 'М' => Some("m"),
        'н' | 'Н' => Some("n"),
        'о' | 'О' => Some("o"),
        'п' | 'П' => Some("p"),
        'р' | 'Р' => Some("r"),
        'с' | 'С' => Some("s"),
        'т' | 'Т' => Some("t"),
        'у' | 'У' => Some("u"),
        'ф' | 'Ф' => Some("f"),
        'х' | 'Х' => Some("kh"),
        'ц' | 'Ц' => Some("ts"),
        'ч' | 'Ч' => Some("ch"),
        'ш' | 'Ш' => Some("sh"),
        'щ' | 'Щ' => Some("shch"),
        'ъ' | 'Ъ' | 'ь' | 'Ь' => Some(""),
        'ю' | 'Ю' => Some("yu"),
        'я' | 'Я' => Some("ya"),
        _ => None,
    }
}

/// Converts a display name into a cross-platform filesystem-safe ASCII slug (`[a-z0-9-]`).
///
/// Protects against path traversal (`..`, `/`, `\`), empty names, and Windows reserved device names.
pub fn slugify_instance_id(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(KosterError::InvalidName(
            "Instance name cannot be empty".to_string(),
        ));
    }

    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(KosterError::InvalidName(format!(
            "Instance name '{trimmed}' contains forbidden path characters"
        )));
    }

    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_dash = true; // Prevents leading '-'

    for ch in trimmed.chars() {
        if let Some(latin) = transliterate_cyrillic(ch) {
            if !latin.is_empty() {
                slug.push_str(latin);
                prev_dash = false;
            }
        } else if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }

    if slug.len() > MAX_SLUG_LEN {
        slug.truncate(MAX_SLUG_LEN);
        while slug.ends_with('-') {
            slug.pop();
        }
    }

    if slug.is_empty() {
        return Err(KosterError::InvalidName(format!(
            "Instance name '{trimmed}' does not contain usable characters"
        )));
    }

    if is_windows_reserved(&slug) {
        return Err(KosterError::InvalidName(format!(
            "Instance ID '{slug}' is a reserved Windows device name"
        )));
    }

    Ok(slug)
}

/// Validates an already-formed instance directory identifier before filesystem access.
pub fn validate_instance_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > MAX_SLUG_LEN {
        return Err(KosterError::InvalidName(format!(
            "Invalid instance ID '{id}'"
        )));
    }
    if id.starts_with('-') || id.ends_with('-') {
        return Err(KosterError::InvalidName(format!(
            "Instance ID '{id}' cannot start or end with '-'"
        )));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(KosterError::InvalidName(format!(
            "Instance ID '{id}' contains disallowed characters"
        )));
    }
    if is_windows_reserved(id) {
        return Err(KosterError::InvalidName(format!(
            "Instance ID '{id}' is a reserved Windows device name"
        )));
    }
    Ok(())
}

fn current_unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_safe_icon_filename(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || trimmed.contains(':')
    {
        return false;
    }
    let mut comps = Path::new(trimmed).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn normalize_icon_extension(raw_ext: &str) -> Result<String> {
    let ext = raw_ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if ALLOWED_ICON_EXTS.contains(&ext.as_str()) {
        Ok(ext)
    } else {
        Err(KosterError::InvalidConfig(format!(
            "Неподдерживаемый формат иконки '{raw_ext}'. Допустимы: PNG, JPG, WEBP, GIF, SVG"
        )))
    }
}

fn create_game_subdirs(instance_dir: &Path) -> Result<()> {
    let game_dir = instance_dir.join("game");
    for subdir in GAME_SUBDIRS {
        fs::create_dir_all(game_dir.join(subdir))?;
    }
    Ok(())
}

/// Manages CRUD and filesystem lifecycle of Minecraft instances.
#[derive(Debug, Clone)]
pub struct InstanceManager {
    paths: KosterPaths,
}

impl InstanceManager {
    pub fn new(paths: KosterPaths) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &KosterPaths {
        &self.paths
    }

    /// Returns the isolated `game/` directory for an instance.
    pub fn game_dir(&self, id: &str) -> Result<PathBuf> {
        validate_instance_id(id)?;
        Ok(self.paths.instance_dir(id).join("game"))
    }

    /// Lists all valid instances sorted alphabetically by display name, then ID.
    pub fn list(&self) -> Result<Vec<InstanceConfig>> {
        let dir = self.paths.instances_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };

        let mut instances = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Some(dir_name) = entry.file_name().to_str().map(str::to_string) else {
                warn!(
                    path = %entry.path().display(),
                    "Skipping instance directory with non-UTF-8 name"
                );
                continue;
            };
            if let Err(err) = validate_instance_id(&dir_name) {
                warn!(
                    dir = %dir_name,
                    error = %err,
                    "Skipping directory with invalid instance ID"
                );
                continue;
            }
            let config_path = entry.path().join(INSTANCE_CONFIG_FILE);
            if !config_path.is_file() {
                continue;
            }
            match fs::read(&config_path)
                .map_err(KosterError::from)
                .and_then(|bytes| {
                    serde_json::from_slice::<InstanceConfig>(&bytes).map_err(Into::into)
                }) {
                Ok(mut cfg) => {
                    if cfg.id != dir_name {
                        warn!(
                            config_id = %cfg.id,
                            dir_name = %dir_name,
                            "Instance config id does not match directory name; normalizing"
                        );
                        cfg.id = dir_name;
                    }
                    instances.push(cfg);
                }
                Err(err) => {
                    warn!(
                        path = %config_path.display(),
                        error = %err,
                        "Skipping unreadable instance configuration"
                    );
                }
            }
        }

        instances.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });

        Ok(instances)
    }

    /// Loads a single instance configuration by its slug ID.
    pub fn get(&self, id: &str) -> Result<InstanceConfig> {
        validate_instance_id(id)?;
        let config_path = self.paths.instance_dir(id).join(INSTANCE_CONFIG_FILE);
        match fs::read(&config_path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                Err(KosterError::InstanceNotFound(id.to_string()))
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Creates a new isolated instance directory and writes `instance.json`.
    pub fn create(
        &self,
        name: &str,
        mc_version: &str,
        loader: ModLoader,
        memory_mb: Option<u32>,
    ) -> Result<InstanceConfig> {
        let trimmed_name = name.trim();
        let trimmed_version = mc_version.trim();

        if trimmed_version.is_empty() {
            return Err(KosterError::InvalidName(
                "Minecraft version cannot be empty".to_string(),
            ));
        }

        let id = slugify_instance_id(trimmed_name)?;
        if self.paths.instance_dir(&id).exists() {
            return Err(KosterError::InstanceAlreadyExists(id));
        }

        self.create_with_id(&id, trimmed_name, trimmed_version, loader, memory_mb)
    }

    /// Creates a new isolated instance, automatically appending `-2`, `-3`, ... when the base slug is taken.
    pub fn create_unique(
        &self,
        name: &str,
        mc_version: &str,
        loader: ModLoader,
        memory_mb: Option<u32>,
    ) -> Result<InstanceConfig> {
        let trimmed_name = name.trim();
        let trimmed_version = mc_version.trim();

        if trimmed_version.is_empty() {
            return Err(KosterError::InvalidName(
                "Minecraft version cannot be empty".to_string(),
            ));
        }

        let base_id = slugify_instance_id(trimmed_name)?;
        let mut chosen_id = None;

        if !self.paths.instance_dir(&base_id).exists() {
            chosen_id = Some(base_id.clone());
        } else {
            for idx in 2..=9999_u32 {
                let suffix = format!("-{idx}");
                let max_prefix_len = MAX_SLUG_LEN.saturating_sub(suffix.len());
                let mut prefix = if base_id.len() > max_prefix_len {
                    base_id[..max_prefix_len].to_string()
                } else {
                    base_id.clone()
                };
                while prefix.ends_with('-') {
                    prefix.pop();
                }
                if prefix.is_empty() {
                    prefix = "pack".to_string();
                }
                let candidate = format!("{prefix}{suffix}");
                if !self.paths.instance_dir(&candidate).exists() {
                    chosen_id = Some(candidate);
                    break;
                }
            }
        }

        let id = chosen_id.ok_or_else(|| KosterError::InstanceAlreadyExists(base_id))?;
        self.create_with_id(&id, trimmed_name, trimmed_version, loader, memory_mb)
    }

    fn create_with_id(
        &self,
        id: &str,
        trimmed_name: &str,
        trimmed_version: &str,
        loader: ModLoader,
        memory_mb: Option<u32>,
    ) -> Result<InstanceConfig> {
        validate_instance_id(id)?;
        let instance_dir = self.paths.instance_dir(id);
        if instance_dir.exists() {
            return Err(KosterError::InstanceAlreadyExists(id.to_string()));
        }

        if let Err(err) = create_game_subdirs(&instance_dir) {
            let _ = fs::remove_dir_all(&instance_dir);
            return Err(err);
        }

        let config = InstanceConfig {
            id: id.to_string(),
            name: trimmed_name.to_string(),
            mc_version: trimmed_version.to_string(),
            loader,
            memory_mb,
            java_path: None,
            jvm_args: Vec::new(),
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: current_unix_timestamp(),
            last_played_unix: None,
        };

        let config_path = instance_dir.join(INSTANCE_CONFIG_FILE);
        if let Err(err) = write_json_atomic(&config_path, &config) {
            let _ = fs::remove_dir_all(&instance_dir);
            return Err(err);
        }

        Ok(config)
    }

    /// Returns the validated path to an instance's custom icon file if configured and present on disk.
    pub fn icon_path(&self, cfg: &InstanceConfig) -> Option<PathBuf> {
        validate_instance_id(&cfg.id).ok()?;
        let fname = cfg.icon_file.as_deref()?.trim();
        if !is_safe_icon_filename(fname) {
            return None;
        }
        let path = self.paths.instance_dir(&cfg.id).join(fname);
        path.is_file().then_some(path)
    }

    /// Validates and sets a custom instance icon from a local image file (`<= 4 MiB`).
    pub fn set_instance_icon(&self, id: &str, source_path: &Path) -> Result<InstanceConfig> {
        let raw_ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .ok_or_else(|| {
                KosterError::InvalidConfig(
                    "Не удалось определить расширение файла иконки".to_string(),
                )
            })?;
        let norm_ext = normalize_icon_extension(raw_ext)?;

        let meta = fs::metadata(source_path)?;
        if !meta.is_file() {
            return Err(KosterError::InvalidConfig(
                "Выбранный путь иконки не является файлом".to_string(),
            ));
        }
        if meta.len() == 0 || meta.len() > MAX_INSTANCE_ICON_BYTES as u64 {
            return Err(KosterError::InvalidConfig(format!(
                "Размер иконки должен быть от 1 байта до {} МБ",
                MAX_INSTANCE_ICON_BYTES / (1024 * 1024)
            )));
        }

        let bytes = fs::read(source_path)?;
        self.set_instance_icon_bytes(id, &norm_ext, &bytes)
    }

    /// Atomically writes custom icon bytes (`<= 4 MiB`) to `<instance_dir>/icon.<ext>` and updates `instance.json`.
    pub fn set_instance_icon_bytes(
        &self,
        id: &str,
        ext: &str,
        bytes: &[u8],
    ) -> Result<InstanceConfig> {
        let mut cfg = self.get(id)?;
        let norm_ext = normalize_icon_extension(ext)?;

        if bytes.is_empty() || bytes.len() > MAX_INSTANCE_ICON_BYTES {
            return Err(KosterError::InvalidConfig(format!(
                "Размер иконки должен быть от 1 байта до {} МБ",
                MAX_INSTANCE_ICON_BYTES / (1024 * 1024)
            )));
        }

        let new_filename = format!("icon.{norm_ext}");
        let instance_dir = self.paths.instance_dir(&cfg.id);
        let new_path = instance_dir.join(&new_filename);
        let old_path = self.icon_path(&cfg);

        write_bytes_atomic(&new_path, bytes)?;

        cfg.icon_file = Some(new_filename);
        if let Err(err) = self.update(&cfg) {
            if old_path.as_ref() != Some(&new_path) {
                let _ = fs::remove_file(&new_path);
            }
            return Err(err);
        }

        if let Some(prev) = old_path
            && prev != new_path
        {
            let _ = fs::remove_file(prev);
        }

        Ok(cfg)
    }

    /// Removes the custom icon file from disk (if present) and clears `icon_file` in `instance.json`.
    pub fn clear_instance_icon(&self, id: &str) -> Result<InstanceConfig> {
        let mut cfg = self.get(id)?;
        if let Some(old_path) = self.icon_path(&cfg) {
            let _ = fs::remove_file(old_path);
        }
        cfg.icon_file = None;
        self.update(&cfg)?;
        Ok(cfg)
    }

    /// Returns the validated path to an instance's personal background file if configured and present on disk.
    pub fn background_path(&self, cfg: &InstanceConfig) -> Option<PathBuf> {
        validate_instance_id(&cfg.id).ok()?;
        let fname = cfg.background_file.as_deref()?.trim();
        if !is_safe_background_filename(fname) {
            return None;
        }
        let path = self.paths.instance_dir(&cfg.id).join(fname);
        path.is_file().then_some(path)
    }

    /// Validates and sets a personal background image (`<= 16 MiB`) for an instance,
    /// atomically writing `<instance_dir>/background.<ext>` and removing any prior background file.
    pub fn set_instance_background(&self, id: &str, source_path: &Path) -> Result<InstanceConfig> {
        let mut cfg = self.get(id)?;
        let raw_ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .ok_or_else(|| {
                KosterError::InvalidConfig(
                    "Не удалось определить расширение файла фона".to_string(),
                )
            })?;
        let norm_ext = normalize_background_extension(raw_ext)?;

        let meta = fs::metadata(source_path)?;
        if !meta.is_file() {
            return Err(KosterError::InvalidConfig(
                "Выбранный путь фона не является файлом".to_string(),
            ));
        }
        if meta.len() == 0 || meta.len() > MAX_INSTANCE_BACKGROUND_BYTES as u64 {
            return Err(KosterError::InvalidConfig(format!(
                "Размер фона должен быть от 1 байта до {} МБ",
                MAX_INSTANCE_BACKGROUND_BYTES / (1024 * 1024)
            )));
        }

        let bytes = fs::read(source_path)?;
        if bytes.is_empty() || bytes.len() > MAX_INSTANCE_BACKGROUND_BYTES {
            return Err(KosterError::InvalidConfig(format!(
                "Размер фона должен быть от 1 байта до {} МБ",
                MAX_INSTANCE_BACKGROUND_BYTES / (1024 * 1024)
            )));
        }

        let new_filename = format!("background.{norm_ext}");
        let instance_dir = self.paths.instance_dir(&cfg.id);
        let new_path = instance_dir.join(&new_filename);
        let old_path = self.background_path(&cfg);

        write_bytes_atomic(&new_path, &bytes)?;

        cfg.background_file = Some(new_filename);
        if let Err(err) = self.update(&cfg) {
            if old_path.as_ref() != Some(&new_path) {
                let _ = fs::remove_file(&new_path);
            }
            return Err(err);
        }

        if let Some(prev) = old_path
            && prev != new_path
        {
            let _ = fs::remove_file(prev);
        }

        Ok(cfg)
    }

    /// Removes the personal background file from disk (if present) and clears `background_file`.
    pub fn clear_instance_background(&self, id: &str) -> Result<InstanceConfig> {
        let mut cfg = self.get(id)?;
        if let Some(old_path) = self.background_path(&cfg) {
            let _ = fs::remove_file(old_path);
        }
        cfg.background_file = None;
        self.update(&cfg)?;
        Ok(cfg)
    }

    /// Updates an existing instance's `instance.json` atomically.
    pub fn update(&self, config: &InstanceConfig) -> Result<()> {
        validate_instance_id(&config.id)?;
        if config.name.trim().is_empty() {
            return Err(KosterError::InvalidName(
                "Instance name cannot be empty".to_string(),
            ));
        }
        if config.mc_version.trim().is_empty() {
            return Err(KosterError::InvalidName(
                "Minecraft version cannot be empty".to_string(),
            ));
        }

        let config_path = self.paths.instance_dir(&config.id).join(INSTANCE_CONFIG_FILE);
        if !config_path.is_file() {
            return Err(KosterError::InstanceNotFound(config.id.clone()));
        }

        write_json_atomic(&config_path, config)
    }

    /// Permanently deletes an instance and all files inside its folder.
    pub fn delete(&self, id: &str) -> Result<()> {
        validate_instance_id(id)?;
        let instance_dir = self.paths.instance_dir(id);
        if !instance_dir.exists() {
            return Err(KosterError::InstanceNotFound(id.to_string()));
        }
        fs::remove_dir_all(&instance_dir)?;
        Ok(())
    }

    /// Duplicates an existing instance (`instance.json` + full `game/` directory) under `new_name`.
    pub fn duplicate(&self, id: &str, new_name: &str) -> Result<InstanceConfig> {
        let source_cfg = self.get(id)?;
        let trimmed_name = new_name.trim();
        let new_id = slugify_instance_id(trimmed_name)?;

        let src_dir = self.paths.instance_dir(id);
        let dst_dir = self.paths.instance_dir(&new_id);
        if dst_dir.exists() {
            return Err(KosterError::InstanceAlreadyExists(new_id));
        }

        let copy_res = (|| -> Result<InstanceConfig> {
            create_game_subdirs(&dst_dir)?;
            let src_game = src_dir.join("game");
            if src_game.is_dir() {
                copy_dir_recursive(&src_game, &dst_dir.join("game"))?;
            }

            let mut new_cfg = source_cfg.clone();
            new_cfg.id = new_id;
            new_cfg.name = trimmed_name.to_string();
            new_cfg.created_at_unix = current_unix_timestamp();
            new_cfg.last_played_unix = None;

            if let Some(src_icon_path) = self.icon_path(&source_cfg)
                && let Some(icon_name) = source_cfg.icon_file.as_deref()
            {
                fs::copy(&src_icon_path, dst_dir.join(icon_name))?;
                new_cfg.icon_file = Some(icon_name.to_string());
            } else {
                new_cfg.icon_file = None;
            }

            if let Some(src_bg_path) = self.background_path(&source_cfg)
                && let Some(bg_name) = source_cfg.background_file.as_deref()
            {
                fs::copy(&src_bg_path, dst_dir.join(bg_name))?;
                new_cfg.background_file = Some(bg_name.to_string());
            } else {
                new_cfg.background_file = None;
            }

            write_json_atomic(&dst_dir.join(INSTANCE_CONFIG_FILE), &new_cfg)?;
            Ok(new_cfg)
        })();

        if copy_res.is_err() {
            let _ = fs::remove_dir_all(&dst_dir);
        }

        copy_res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn slugify_handles_cyrillic_spaces_traversal_and_windows_reserved() {
        assert_eq!(slugify_instance_id("Костёр 1.21.4").unwrap(), "kostyor-1-21-4");
        assert_eq!(
            slugify_instance_id("  Выживание   с друзьями!  ").unwrap(),
            "vyzhivanie-s-druzyami"
        );
        assert_eq!(slugify_instance_id("Fabric_Tech 2025").unwrap(), "fabric-tech-2025");

        // Path traversal and separators must be rejected
        assert!(slugify_instance_id("../etc").is_err());
        assert!(slugify_instance_id("..\\windows\\system32").is_err());
        assert!(slugify_instance_id("foo/bar").is_err());
        assert!(slugify_instance_id("..").is_err());
        assert!(slugify_instance_id("   ").is_err());
        assert!(slugify_instance_id("!!!").is_err());

        // Windows reserved device names must be rejected (case-insensitive)
        for reserved in ["CON", "con", "NUL", "Prn", "AUX", "COM1", "com9", "LPT1", "lpt9"] {
            assert!(
                slugify_instance_id(reserved).is_err(),
                "Expected Windows reserved name '{reserved}' to fail"
            );
        }
    }

    #[test]
    fn instance_manager_full_lifecycle_including_duplicate_mods() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        // Create
        let created = mgr
            .create(
                "Выживание 1.21",
                "1.21.4",
                ModLoader::Fabric {
                    version: "0.16.10".to_string(),
                },
                Some(6144),
            )
            .unwrap();
        assert_eq!(created.id, "vyzhivanie-1-21");
        assert!(mgr.game_dir(&created.id).unwrap().join("mods").is_dir());
        assert!(mgr.game_dir(&created.id).unwrap().join("config").is_dir());
        assert!(mgr.game_dir(&created.id).unwrap().join("saves").is_dir());
        assert!(
            mgr.game_dir(&created.id)
                .unwrap()
                .join("resourcepacks")
                .is_dir()
        );
        assert!(
            mgr.game_dir(&created.id)
                .unwrap()
                .join("shaderpacks")
                .is_dir()
        );

        // Duplicate creation with same slug fails
        assert!(matches!(
            mgr.create("Выживание 1.21", "1.21.4", ModLoader::Vanilla, None),
            Err(KosterError::InstanceAlreadyExists(_))
        ));

        // List
        let listed = mgr.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);

        // Update
        let mut updated = created.clone();
        updated.memory_mb = Some(8192);
        updated.jvm_args.push("-XX:+UseG1GC".to_string());
        mgr.update(&updated).unwrap();
        let fetched = mgr.get(&created.id).unwrap();
        assert_eq!(fetched.memory_mb, Some(8192));
        assert_eq!(fetched.jvm_args, vec!["-XX:+UseG1GC".to_string()]);

        // Place a file inside game/mods/ and duplicate
        let mod_file = mgr
            .game_dir(&created.id)
            .unwrap()
            .join("mods")
            .join("sodium.jar");
        fs::write(&mod_file, b"fake-mod-jar-bytes").unwrap();

        let duplicated = mgr.duplicate(&created.id, "Выживание Копия").unwrap();
        assert_eq!(duplicated.id, "vyzhivanie-kopiya");
        assert_eq!(duplicated.mc_version, "1.21.4");
        assert_eq!(duplicated.memory_mb, Some(8192));
        let copied_mod = mgr
            .game_dir(&duplicated.id)
            .unwrap()
            .join("mods")
            .join("sodium.jar");
        assert_eq!(fs::read(&copied_mod).unwrap(), b"fake-mod-jar-bytes");

        assert_eq!(mgr.list().unwrap().len(), 2);

        // Delete original and verify duplicate stays intact
        mgr.delete(&created.id).unwrap();
        assert!(matches!(
            mgr.get(&created.id),
            Err(KosterError::InstanceNotFound(_))
        ));
        assert_eq!(mgr.list().unwrap().len(), 1);
        assert!(copied_mod.is_file());
    }

    #[test]
    fn list_normalizes_mismatched_config_id_and_skips_invalid_dir_names() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths.clone());

        let created = mgr
            .create("Test Pack", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();
        let renamed_dir = paths.instances_dir().join("renamed-pack");
        fs::rename(paths.instance_dir(&created.id), &renamed_dir).unwrap();

        // Also create a directory with an invalid ID that should be skipped
        let bad_dir = paths.instances_dir().join("INVALID_NAME!");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(
            bad_dir.join(INSTANCE_CONFIG_FILE),
            serde_json::to_vec(&created).unwrap(),
        )
        .unwrap();

        let listed = mgr.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "renamed-pack");
        // Verify get() works with the normalized ID
        assert!(mgr.get(&listed[0].id).is_ok());
    }

    #[test]
    fn custom_icons_and_create_unique_work_safely() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        // create_unique produces base, -2, -3
        let i1 = mgr
            .create_unique("Cool Pack", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();
        let i2 = mgr
            .create_unique("Cool Pack", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();
        let i3 = mgr
            .create_unique("Cool Pack", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();
        assert_eq!(i1.id, "cool-pack");
        assert_eq!(i2.id, "cool-pack-2");
        assert_eq!(i3.id, "cool-pack-3");

        // Reject unsupported extension and > 4 MiB icon
        assert!(mgr.set_instance_icon_bytes(&i1.id, "exe", b"nope").is_err());
        let huge = vec![0_u8; MAX_INSTANCE_ICON_BYTES + 1];
        assert!(mgr.set_instance_icon_bytes(&i1.id, "png", &huge).is_err());

        // Set valid PNG icon and verify icon_path
        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-data";
        let with_png = mgr
            .set_instance_icon_bytes(&i1.id, "png", png_bytes)
            .unwrap();
        assert_eq!(with_png.icon_file.as_deref(), Some("icon.png"));
        let icon_p = mgr.icon_path(&with_png).unwrap();
        assert_eq!(fs::read(&icon_p).unwrap(), png_bytes);

        // Switching to webp removes previous icon.png
        let with_webp = mgr
            .set_instance_icon_bytes(&i1.id, "webp", b"RIFFfakewebp")
            .unwrap();
        assert_eq!(with_webp.icon_file.as_deref(), Some("icon.webp"));
        assert!(!icon_p.exists());
        let webp_p = mgr.icon_path(&with_webp).unwrap();
        assert!(webp_p.is_file());

        // Path traversal in icon_file must return None from icon_path
        let mut tampered = with_webp.clone();
        tampered.icon_file = Some("../outside.png".to_string());
        assert!(mgr.icon_path(&tampered).is_none());

        // duplicate copies the icon file
        let dup = mgr.duplicate(&i1.id, "Cool Pack Copy").unwrap();
        assert_eq!(dup.icon_file.as_deref(), Some("icon.webp"));
        let dup_icon = mgr.icon_path(&dup).unwrap();
        assert_eq!(fs::read(&dup_icon).unwrap(), b"RIFFfakewebp");

        // clear_instance_icon deletes icon from disk and resets config
        let cleared = mgr.clear_instance_icon(&i1.id).unwrap();
        assert!(cleared.icon_file.is_none());
        assert!(mgr.icon_path(&cleared).is_none());
        assert!(!webp_p.exists());
        // Duplicate icon remains untouched
        assert!(dup_icon.is_file());
    }

    #[test]
    fn custom_backgrounds_duplicate_and_size_limit() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let inst = mgr
            .create("Forest Camp", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();

        let src_jpg = tmp.path().join("scene.jpg");
        fs::write(&src_jpg, b"jpeg-bg-data").unwrap();

        let with_bg = mgr.set_instance_background(&inst.id, &src_jpg).unwrap();
        assert_eq!(with_bg.background_file.as_deref(), Some("background.jpg"));
        let bg_path = mgr.background_path(&with_bg).unwrap();
        assert_eq!(fs::read(&bg_path).unwrap(), b"jpeg-bg-data");

        // Replacing with webp removes old background.jpg
        let src_webp = tmp.path().join("scene.webp");
        fs::write(&src_webp, b"webp-bg-data").unwrap();
        let with_webp = mgr.set_instance_background(&inst.id, &src_webp).unwrap();
        assert_eq!(
            with_webp.background_file.as_deref(),
            Some("background.webp")
        );
        assert!(!bg_path.exists());
        let webp_path = mgr.background_path(&with_webp).unwrap();
        assert!(webp_path.is_file());

        // Oversized (> 16 MiB) and bad extension rejected
        let huge = tmp.path().join("huge.png");
        let f = fs::File::create(&huge).unwrap();
        f.set_len((MAX_INSTANCE_BACKGROUND_BYTES as u64) + 1)
            .unwrap();
        assert!(mgr.set_instance_background(&inst.id, &huge).is_err());

        let bad_ext = tmp.path().join("bad.svg");
        fs::write(&bad_ext, b"<svg/>").unwrap();
        assert!(mgr.set_instance_background(&inst.id, &bad_ext).is_err());

        // Duplicate preserves personal background
        let dup = mgr.duplicate(&inst.id, "Forest Camp Copy").unwrap();
        assert_eq!(dup.background_file.as_deref(), Some("background.webp"));
        let dup_bg = mgr.background_path(&dup).unwrap();
        assert_eq!(fs::read(&dup_bg).unwrap(), b"webp-bg-data");

        // Clear removes file on original but keeps duplicate intact
        let cleared = mgr.clear_instance_background(&inst.id).unwrap();
        assert!(cleared.background_file.is_none());
        assert!(mgr.background_path(&cleared).is_none());
        assert!(!webp_path.exists());
        assert!(dup_bg.is_file());
    }
}
