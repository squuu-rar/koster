use serde::{Deserialize, Serialize};

/// Category of downloadable Minecraft content supported in the catalog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    #[default]
    Mods,
    Modpacks,
    ResourcePacks,
    Shaders,
}

impl ContentKind {
    pub const ALL: [Self; 4] = [Self::Mods, Self::Modpacks, Self::ResourcePacks, Self::Shaders];
    /// Categories managed inside an existing instance's "Контент" tab (modpacks create new instances).
    pub const INSTANCE_CONTENT: [Self; 3] = [Self::Mods, Self::ResourcePacks, Self::Shaders];

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Mods => "Моды",
            Self::Modpacks => "Модпаки",
            Self::ResourcePacks => "Ресурспаки",
            Self::Shaders => "Шейдеры",
        }
    }

    pub fn modrinth_project_type(self) -> &'static str {
        match self {
            Self::Mods => "mod",
            Self::Modpacks => "modpack",
            Self::ResourcePacks => "resourcepack",
            Self::Shaders => "shader",
        }
    }

    pub fn curseforge_class_id(self) -> u32 {
        match self {
            Self::Mods => 6,
            Self::Modpacks => 4471,
            Self::ResourcePacks => 12,
            Self::Shaders => 6552,
        }
    }

    /// Only mods require the currently selected instance to have Fabric/Forge/NeoForge;
    /// modpacks create a brand-new instance, and resource packs / shaders work on Vanilla too.
    pub fn requires_loader(self) -> bool {
        matches!(self, Self::Mods)
    }

    /// Subdirectory inside `<instance>/game/` where files of this kind are installed.
    pub fn game_subdir(self) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::Modpacks => "modpacks",
            Self::ResourcePacks => "resourcepacks",
            Self::Shaders => "shaderpacks",
        }
    }

    /// Sidecar metadata registry filename stored inside `<instance>/`.
    pub fn meta_filename(self) -> &'static str {
        match self {
            Self::Mods => "mods_meta.json",
            Self::Modpacks => "modpacks_meta.json",
            Self::ResourcePacks => "resourcepacks_meta.json",
            Self::Shaders => "shaderpacks_meta.json",
        }
    }

    /// Expected primary file extension (lowercase, with leading dot).
    pub fn primary_extension(self) -> &'static str {
        match self {
            Self::Mods => ".jar",
            Self::Modpacks => ".mrpack",
            Self::ResourcePacks | Self::Shaders => ".zip",
        }
    }
}

/// Origin platform for a catalog item or installed mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModSource {
    Modrinth,
    CurseForge,
    Local,
}

impl ModSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Modrinth => "Modrinth",
            Self::CurseForge => "CurseForge",
            Self::Local => "Локальный",
        }
    }
}

/// Client/server environment requirement reported by Modrinth / CurseForge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideSupport {
    Required,
    Optional,
    Unsupported,
    #[default]
    Unknown,
}

impl SideSupport {
    pub fn from_modrinth_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "required" => Self::Required,
            "optional" => Self::Optional,
            "unsupported" => Self::Unsupported,
            _ => Self::Unknown,
        }
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Required => "Обязателен",
            Self::Optional => "Опционально",
            Self::Unsupported => "Не поддерживается",
            Self::Unknown => "Не указано",
        }
    }
}

/// Sort order for catalog queries across Modrinth and CurseForge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSort {
    #[default]
    Downloads,
    Relevance,
    Updated,
    Newest,
}

impl CatalogSort {
    pub const ALL: [Self; 4] = [Self::Downloads, Self::Relevance, Self::Updated, Self::Newest];

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Downloads => "По популярности",
            Self::Relevance => "По релевантности",
            Self::Updated => "Обновлённые",
            Self::Newest => "Новые",
        }
    }

    pub fn modrinth_index(self, has_query: bool) -> &'static str {
        match self {
            Self::Downloads => "downloads",
            Self::Relevance => {
                if has_query {
                    "relevance"
                } else {
                    "downloads"
                }
            }
            Self::Updated => "updated",
            Self::Newest => "newest",
        }
    }

    /// CurseForge `sortField`: 2 = Popularity, 3 = LastUpdated, 6 = TotalDownloads, 11 = ReleasedDate.
    pub fn curseforge_sort_field(self) -> u32 {
        match self {
            Self::Downloads => 6,
            Self::Relevance => 2,
            Self::Updated => 3,
            Self::Newest => 11,
        }
    }
}

impl std::fmt::Display for CatalogSort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label_ru())
    }
}

/// High-level mod category filter mapped onto Modrinth slugs and CurseForge category IDs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogCategory {
    #[default]
    All,
    Optimization,
    Technology,
    Magic,
    Adventure,
    Decoration,
    Storage,
    Utility,
    Worldgen,
    Equipment,
    Mobs,
}

impl CatalogCategory {
    pub const ALL: [Self; 11] = [
        Self::All,
        Self::Optimization,
        Self::Technology,
        Self::Magic,
        Self::Adventure,
        Self::Decoration,
        Self::Storage,
        Self::Utility,
        Self::Worldgen,
        Self::Equipment,
        Self::Mobs,
    ];

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::All => "Все",
            Self::Optimization => "Оптимизация",
            Self::Technology => "Технологии",
            Self::Magic => "Магия",
            Self::Adventure => "Приключения",
            Self::Decoration => "Декор",
            Self::Storage => "Хранение",
            Self::Utility => "Утилиты",
            Self::Worldgen => "Генерация мира",
            Self::Equipment => "Снаряжение",
            Self::Mobs => "Мобы",
        }
    }

    pub fn modrinth_slug(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Optimization => Some("optimization"),
            Self::Technology => Some("technology"),
            Self::Magic => Some("magic"),
            Self::Adventure => Some("adventure"),
            Self::Decoration => Some("decoration"),
            Self::Storage => Some("storage"),
            Self::Utility => Some("utility"),
            Self::Worldgen => Some("worldgen"),
            Self::Equipment => Some("equipment"),
            Self::Mobs => Some("mobs"),
        }
    }

    pub fn curseforge_category_id(self) -> Option<u32> {
        match self {
            Self::All => None,
            Self::Optimization => Some(6814),
            Self::Technology => Some(412),
            Self::Magic => Some(419),
            Self::Adventure => Some(422),
            Self::Decoration => Some(424),
            Self::Storage => Some(420),
            Self::Utility => Some(5191),
            Self::Worldgen => Some(406),
            Self::Equipment => Some(434),
            Self::Mobs => Some(411),
        }
    }
}

/// Release stability channel of a mod version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionChannel {
    #[default]
    Release,
    Beta,
    Alpha,
}

impl VersionChannel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Release => "Release",
            Self::Beta => "Beta",
            Self::Alpha => "Alpha",
        }
    }
}

/// Relationship type for a mod version dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

impl DependencyKind {
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Required => "Обязательно",
            Self::Optional => "Опционально",
            Self::Incompatible => "Несовместимо",
            Self::Embedded => "Встроено",
        }
    }
}

/// Dependency entry displayed on a version card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDependencyInfo {
    pub kind: DependencyKind,
    pub project_id: String,
    pub version_id: Option<String>,
    pub resolved_title: Option<String>,
}

/// Screenshot item in a project's gallery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGalleryImage {
    pub url: String,
    pub raw_url: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
}

/// External links exposed on a project details page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLinks {
    pub website_url: String,
    pub source_url: Option<String>,
    pub wiki_url: Option<String>,
    pub issues_url: Option<String>,
    pub discord_url: Option<String>,
}

/// Complete project page metadata returned by Modrinth or CurseForge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDetails {
    pub source: ModSource,
    pub kind: ContentKind,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub body_markdown: String,
    pub author: String,
    pub downloads: u64,
    pub followers: Option<u64>,
    pub icon_url: Option<String>,
    pub categories: Vec<String>,
    pub license: Option<String>,
    pub client_side: SideSupport,
    pub server_side: SideSupport,
    pub links: ProjectLinks,
    pub gallery: Vec<ProjectGalleryImage>,
}

/// Single downloadable version item shown on the Versions sub-tab and used for updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectVersionItem {
    pub source: ModSource,
    pub project_id: String,
    pub version_id: String,
    pub name: String,
    pub version_number: String,
    pub channel: VersionChannel,
    pub date_published: String,
    pub downloads: u64,
    pub file_name: String,
    pub file_size_bytes: Option<u64>,
    pub download_url: Option<String>,
    pub sha1: Option<String>,
    pub changelog_markdown: Option<String>,
    pub dependencies: Vec<ModDependencyInfo>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub compatible_with_instance: bool,
}

/// Detected available update for an installed mod/content file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModUpdateCandidate {
    pub installed_filename: String,
    pub mod_name: String,
    pub source: ModSource,
    pub project_id: String,
    pub current_version: Option<String>,
    pub latest_version: ProjectVersionItem,
}

/// Unified search result item returned by Modrinth or CurseForge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModSearchHit {
    pub source: ModSource,
    pub kind: ContentKind,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub website_url: String,
    pub icon_url: Option<String>,
    pub categories: Vec<String>,
    pub client_side: Option<SideSupport>,
    pub server_side: Option<SideSupport>,
}

impl Default for ModSearchHit {
    fn default() -> Self {
        Self {
            source: ModSource::Modrinth,
            kind: ContentKind::Mods,
            id: String::new(),
            slug: String::new(),
            title: String::new(),
            description: String::new(),
            author: String::new(),
            downloads: 0,
            website_url: String::new(),
            icon_url: None,
            categories: Vec::new(),
            client_side: None,
            server_side: None,
        }
    }
}

/// Paginated search response from a catalog provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSearchPage {
    pub hits: Vec<ModSearchHit>,
    pub total_hits: u64,
}

/// Persistent metadata stored in `mods_meta.json` (or equivalent sidecar) for an installed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledModMeta {
    pub filename: String,
    pub name: String,
    pub source: ModSource,
    pub project_id: Option<String>,
    pub slug: Option<String>,
    pub version_id: Option<String>,
    pub version_number: Option<String>,
    pub installed_by_optimizer: bool,
    pub icon_url: Option<String>,
    #[serde(default)]
    pub incompatible_ids: Vec<String>,
}

impl Default for InstalledModMeta {
    fn default() -> Self {
        Self {
            filename: String::new(),
            name: String::new(),
            source: ModSource::Local,
            project_id: None,
            slug: None,
            version_id: None,
            version_number: None,
            installed_by_optimizer: false,
            icon_url: None,
            incompatible_ids: Vec::new(),
        }
    }
}

/// Live entry representing a file discovered in `game/mods/` (or `resourcepacks/` / `shaderpacks/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledModEntry {
    pub filename: String,
    pub enabled: bool,
    pub file_size_bytes: u64,
    pub meta: Option<InstalledModMeta>,
}

/// Summary returned after installing a mod/pack and its required dependencies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallModOutcome {
    pub installed_files: Vec<String>,
    pub skipped_already_installed: Vec<String>,
    pub installed_dependencies: Vec<String>,
}
