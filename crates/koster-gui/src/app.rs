use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::futures::SinkExt;
use iced::widget::{button, column, container, image, markdown, row, rule, space, stack, svg, text};
use iced::{Alignment, Element, Length, Padding, Task, Theme, clipboard};
use koster_core::{
    Account, AccountKind, AccountStore, AppConfig, CatalogCategory, CatalogSort, ContentKind,
    DownloadProgress, ExternalDiscovery, ExternalProfile, ExternalWorld, HardwareProfile,
    HttpClient, ImportOptions, InstallModOutcome, InstalledModEntry, InstanceConfig,
    InstanceManager, InstanceWorldEntry, KosterError, KosterPaths, LaunchCancelToken, LaunchEvent,
    LaunchRequest, MAX_GALLERY_IMAGE_BYTES, MAX_ICON_BYTES, ManualDownloadItem, ManualPickupResult,
    MirrorConfig, ModConflict, ModDependencyInfo, ModLoader, ModSearchHit, ModSource,
    ModUpdateCandidate, ModpackFormat, ModpackInstallEvent, ModpackPreview, OptimizationBackup,
    OptimizationModsReport, ProgressCallback, ProjectDetails, ProjectGalleryImage,
    ProjectVersionItem, ProxyConfig, VersionChannel, analyze_installed_conflicts,
    apply_optimization_to_instance, check_candidate_conflicts, check_curseforge_updates,
    check_modrinth_updates, default_download_dirs, delete_instance_world, detect_hardware,
    discover_external_launchers, elyby, fetch_cached_image_bytes, fetch_curseforge_file_changelog,
    fetch_curseforge_project_details, fetch_curseforge_project_versions, fetch_fabric_loaders,
    fetch_forge_versions, fetch_modrinth_project_details, fetch_modrinth_project_versions,
    fetch_neoforge_versions, fetch_version_manifest, import_external_profile,
    import_world_from_folder, import_world_from_zip, inspect_custom_minecraft_folder,
    inspect_modpack_archive, install_curseforge_content, install_curseforge_pack_from_file,
    install_curseforge_specific_file, install_modpack_from_catalog, install_modrinth_project,
    install_modrinth_specific_version, install_mrpack_from_file, install_optimization_mods,
    install_skins_mod_preset, is_predominantly_cyrillic, list_installed_content,
    list_instance_worlds, load_optimization_backup, read_cached_image_if_present, recommend_ram_mb,
    remove_content, resolve_curseforge_api_key, revert_optimization_for_instance,
    run_launch_pipeline, scan_and_pickup_manual_downloads, search_curseforge, search_modrinth,
    toggle_content, translate_markdown_to_ru, translate_text_to_ru,
};
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::icons;
use crate::theme::{self, BannerTone};
use crate::views;

/// Maximum number of log lines retained in the console ring buffer.
pub const MAX_CONSOLE_LINES: usize = 2000;

/// Sentinel label in mod loader version pick lists meaning "auto-select recommended".
pub const LOADER_AUTO_OPTION: &str = "Авто (рекомендуемая)";

/// Sentinel label in modpack MC version filter meaning "any Minecraft version".
pub const MODPACK_MC_ANY_OPTION: &str = "Любая MC";

const CATALOG_PAGE_SIZE: u32 = 20;
pub const MAX_IMAGE_RETRIES: u8 = 2;

/// Two-level navigation inside the Instances tab (Modrinth App + Pechka style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceViewMode {
    Grid,
    Detail,
}

/// Inner tabs inside an opened instance detail page (`Content` is default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceDetailTab {
    Content,
    Worlds,
    Optimization,
    Settings,
}

/// Lightweight per-instance summary rendered on Level 1 grid cards and Content/Worlds sub-tabs.
#[derive(Debug, Clone, Default)]
pub struct InstanceCardMeta {
    pub mods_count: usize,
    pub resourcepacks_count: usize,
    pub shaders_count: usize,
    pub worlds_count: usize,
    pub is_optimized_up_to_date: bool,
}

/// Loader filter used in the Modpacks storefront (independent of any selected instance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModpackLoaderFilter {
    Any,
    Fabric,
    NeoForge,
    Forge,
}

impl ModpackLoaderFilter {
    pub const ALL: [Self; 4] = [Self::Any, Self::Fabric, Self::NeoForge, Self::Forge];

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Любой загрузчик",
            Self::Fabric => "Fabric",
            Self::NeoForge => "NeoForge",
            Self::Forge => "Forge",
        }
    }

    pub fn to_mod_loader(self) -> ModLoader {
        match self {
            Self::Any => ModLoader::Vanilla,
            Self::Fabric => ModLoader::Fabric {
                version: String::new(),
            },
            Self::NeoForge => ModLoader::NeoForge {
                version: String::new(),
            },
            Self::Forge => ModLoader::Forge {
                version: String::new(),
            },
        }
    }
}

impl std::fmt::Display for ModpackLoaderFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Active modpack installation (from Catalog or local `.mrpack`/`.zip` file).
#[derive(Debug, Clone)]
pub struct ActiveModpackInstall {
    pub title: String,
    pub stage: String,
    pub current: u32,
    pub total: u32,
    pub cancel: LaunchCancelToken,
}

impl ActiveModpackInstall {
    pub fn progress_ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.current as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

/// Prism-style modal state for legally picking up restricted CurseForge files from `~/Downloads`.
#[derive(Debug, Clone)]
pub struct PendingManualModalState {
    pub instance_id: String,
    pub instance_name: String,
    pub items: Vec<ManualDownloadItem>,
    pub picked_up_total: usize,
    pub busy: bool,
    pub status_note: Option<String>,
    pub status_is_error: bool,
}

/// Sub-tabs inside the Import Wizard modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTab {
    Launchers,
    ModpackFile,
    WorldMap,
}

impl ImportTab {
    pub const ALL: [Self; 3] = [Self::Launchers, Self::ModpackFile, Self::WorldMap];

    pub fn label(self) -> &'static str {
        match self {
            Self::Launchers => "Из лаунчеров",
            Self::ModpackFile => "Файл модпака",
            Self::WorldMap => "Карта / Мир",
        }
    }
}

/// Editable per-profile row inside the "Из лаунчеров" tab of the Import Wizard.
#[derive(Debug, Clone)]
pub struct ImportLauncherProfileRow {
    pub profile: ExternalProfile,
    pub custom_name: String,
    pub mc_version: String,
    pub loader: LoaderChoice,
    pub copy_mods: bool,
    pub copy_saves: bool,
    pub copy_resourcepacks: bool,
    pub copy_shaderpacks: bool,
    pub copy_config: bool,
    pub copy_options: bool,
    pub imported: bool,
}

impl ImportLauncherProfileRow {
    pub fn from_profile(profile: ExternalProfile, default_mc: &str) -> Self {
        let mc_version = profile
            .mc_version_hint
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_mc.to_string());
        let loader = profile
            .loader_hint
            .as_ref()
            .map(|l| LoaderChoice::from_loader(l).0)
            .unwrap_or(LoaderChoice::Vanilla);
        let custom_name = profile.name.clone();
        let copy_mods = profile.mods_count > 0;
        let copy_saves = profile.worlds_count > 0;
        let copy_resourcepacks = profile.resourcepacks_count > 0;
        let copy_shaderpacks = profile.shaderpacks_count > 0;
        let copy_options = profile.has_options_txt || profile.has_servers_dat;

        Self {
            profile,
            custom_name,
            mc_version,
            loader,
            copy_mods,
            copy_saves,
            copy_resourcepacks,
            copy_shaderpacks,
            copy_config: true,
            copy_options,
            imported: false,
        }
    }
}

/// Full state of the 3-tab Import Wizard modal.
#[derive(Debug, Clone)]
pub struct ImportWizardState {
    pub active_tab: ImportTab,
    pub scanning: bool,
    pub scanned_once: bool,
    pub profiles: Vec<ImportLauncherProfileRow>,
    pub discovered_worlds: Vec<ExternalWorld>,
    pub importing_profile_idx: Option<usize>,
    pub importing_world_key: Option<String>,
    pub imported_world_keys: HashSet<String>,
    pub world_target_instance_id: Option<String>,
    pub modpack_file_path: Option<PathBuf>,
    pub modpack_preview: Option<ModpackPreview>,
    pub modpack_inspect_error: Option<String>,
    pub modpack_custom_name: String,
    pub world_import_busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl Default for ImportWizardState {
    fn default() -> Self {
        Self {
            active_tab: ImportTab::Launchers,
            scanning: false,
            scanned_once: false,
            profiles: Vec::new(),
            discovered_worlds: Vec::new(),
            importing_profile_idx: None,
            importing_world_key: None,
            imported_world_keys: HashSet::new(),
            world_target_instance_id: None,
            modpack_file_path: None,
            modpack_preview: None,
            modpack_inspect_error: None,
            modpack_custom_name: String::new(),
            world_import_busy: false,
            error: None,
            notice: None,
        }
    }
}

/// Active per-project mod download with live progress, speed calculation, and cancellation.
#[derive(Debug, Clone)]
pub struct ActiveModInstall {
    pub key: String,
    pub title: String,
    pub version_id: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub started_at: Instant,
    pub slow_hint_shown: bool,
    pub cancel: LaunchCancelToken,
}

impl ActiveModInstall {
    /// Human-readable live progress string (e.g. `"42% · 128 КБ/с"` or `"Подготовка..."`).
    pub fn progress_label(&self) -> String {
        if self.downloaded_bytes == 0 {
            return "Подготовка...".to_string();
        }
        let elapsed = self.started_at.elapsed().as_secs_f64().max(0.25);
        let speed_bps = (self.downloaded_bytes as f64 / elapsed) as u64;
        let speed_str = format_speed(speed_bps);

        if let Some(total) = self.total_bytes
            && total > 0
        {
            let pct = ((self.downloaded_bytes as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
            format!("{pct:.0}% · {speed_str}")
        } else {
            format!("{} · {speed_str}", format_bytes_short(self.downloaded_bytes))
        }
    }

    pub fn progress_ratio(&self) -> Option<f32> {
        let total = self.total_bytes?;
        if total == 0 {
            return None;
        }
        Some((self.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0))
    }
}

/// Live stream event emitted while installing a mod or specific version.
#[derive(Debug, Clone)]
pub enum ModInstallEvent {
    Progress {
        key: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        key: String,
        outcome: CatalogInstallOutcome,
    },
}

/// Canonical per-project key used in `installing_projects` and `translated_summaries`.
pub fn project_key(source: ModSource, project_id: &str) -> String {
    format!("{source:?}:{project_id}")
}

fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec >= 1024 * 1024 {
        format!("{:.1} МБ/с", bytes_per_sec as f64 / (1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024 {
        format!("{} КБ/с", bytes_per_sec / 1024)
    } else {
        format!("{bytes_per_sec} Б/с")
    }
}

fn format_bytes_short(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} КБ", bytes / 1024)
    } else {
        format!("{bytes} Б")
    }
}

/// Active navigation tab in the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Instances,
    Mods,
    Console,
    Accounts,
    Settings,
}

/// Cached decoded image handle stored in memory for catalog icons and gallery screenshots.
#[derive(Debug, Clone)]
pub enum CachedImage {
    Raster(image::Handle),
    Svg(svg::Handle),
}

impl CachedImage {
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        let trimmed = bytes
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map(|idx| &bytes[idx..])
            .unwrap_or(&[]);
        if trimmed.starts_with(b"<svg") || trimmed.starts_with(b"<?xml") {
            Some(Self::Svg(svg::Handle::from_memory(bytes)))
        } else {
            Some(Self::Raster(image::Handle::from_bytes(bytes)))
        }
    }
}

/// Active sub-tab inside the full Project Details page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectSubTab {
    Description,
    Versions,
    Gallery,
}

/// Stability channel filter inside the Project Versions sub-tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionChannelFilter {
    All,
    Release,
    Beta,
    Alpha,
}

impl VersionChannelFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Release, Self::Beta, Self::Alpha];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Все",
            Self::Release => "Release",
            Self::Beta => "Beta",
            Self::Alpha => "Alpha",
        }
    }

    pub fn matches(self, ch: VersionChannel) -> bool {
        match self {
            Self::All => true,
            Self::Release => ch == VersionChannel::Release,
            Self::Beta => ch == VersionChannel::Beta,
            Self::Alpha => ch == VersionChannel::Alpha,
        }
    }
}

/// State of the full Project Details page opened inside the Catalog tab.
pub struct ProjectPageState {
    pub request_id: u64,
    pub source: ModSource,
    pub kind: ContentKind,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub author_hint: String,
    pub icon_url: Option<String>,
    pub website_url_hint: String,
    pub details: Option<ProjectDetails>,
    pub details_error: Option<String>,
    pub body_markdown_original: Vec<markdown::Item>,
    pub body_markdown_ru: Option<Vec<markdown::Item>>,
    pub translating_body: bool,
    pub show_translated_body: bool,
    pub versions: Vec<ProjectVersionItem>,
    pub versions_error: Option<String>,
    pub include_all_mc_versions: bool,
    pub loading_details: bool,
    pub loading_versions: bool,
    pub active_subtab: ProjectSubTab,
    pub channel_filter: VersionChannelFilter,
    pub expanded_changelogs: HashMap<String, Vec<markdown::Item>>,
    pub loading_changelog_id: Option<String>,
    pub gallery_index: usize,
}

impl ProjectPageState {
    pub fn active_body_markdown(&self) -> &[markdown::Item] {
        if self.show_translated_body
            && let Some(ru) = &self.body_markdown_ru
        {
            return ru.as_slice();
        }
        &self.body_markdown_original
    }
}

/// Picks the best display URL for a gallery screenshot (balanced web size on Modrinth, full on CurseForge).
pub fn gallery_display_url(source: ModSource, img: &ProjectGalleryImage) -> &str {
    match source {
        ModSource::CurseForge => img.raw_url.as_deref().unwrap_or(img.url.as_str()),
        ModSource::Modrinth | ModSource::Local => img.url.as_str(),
    }
}

/// Source filter inside the Catalog sub-tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSourceFilter {
    All,
    Modrinth,
    CurseForge,
}

impl CatalogSourceFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Modrinth, Self::CurseForge];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Все источники",
            Self::Modrinth => "Modrinth",
            Self::CurseForge => "CurseForge",
        }
    }
}

impl std::fmt::Display for CatalogSourceFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Top status banner displayed in the main content area.
#[derive(Debug, Clone)]
pub struct StatusBanner {
    pub tone: BannerTone,
    pub message: String,
}

/// Single log line stored in the Console ring buffer.
#[derive(Debug, Clone)]
pub struct LogEntry {
    pub is_stderr: bool,
    pub line: String,
}

/// Current lifecycle state of the Minecraft launch pipeline / process.
#[derive(Debug, Clone)]
pub enum ProcessState {
    Idle,
    Preparing {
        instance_name: String,
        stage: String,
        current: u64,
        total: u64,
    },
    Running {
        instance_name: String,
        pid: u32,
    },
    Exited {
        instance_name: String,
        exit_code: Option<i32>,
    },
    Failed {
        error: String,
    },
}

/// Result of an async Ely.by login attempt (Clone-friendly for iced `Message`).
#[derive(Debug, Clone)]
pub enum ElyByAuthOutcome {
    Success(Account),
    TwoFactorRequired,
    Failed(String),
}

/// Result of installing a catalog hit (including CurseForge restricted-distribution case).
#[derive(Debug, Clone)]
pub enum CatalogInstallOutcome {
    Installed {
        title: String,
        outcome: InstallModOutcome,
    },
    Cancelled {
        title: String,
    },
    DistributionRestricted {
        mod_name: String,
        website_url: String,
    },
    Failed(String),
}

/// UI selector enum for mod loaders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoaderChoice {
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
}

impl LoaderChoice {
    pub const ALL: [Self; 4] = [Self::Vanilla, Self::Fabric, Self::Forge, Self::NeoForge];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "Vanilla",
            Self::Fabric => "Fabric",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
        }
    }

    pub fn from_loader(loader: &ModLoader) -> (Self, String) {
        match loader {
            ModLoader::Vanilla => (Self::Vanilla, String::new()),
            ModLoader::Fabric { version } => (Self::Fabric, version.clone()),
            ModLoader::Forge { version } => (Self::Forge, version.clone()),
            ModLoader::NeoForge { version } => (Self::NeoForge, version.clone()),
        }
    }

    pub fn to_loader(self, version: &str) -> ModLoader {
        let ver = version.trim().to_string();
        match self {
            Self::Vanilla => ModLoader::Vanilla,
            Self::Fabric => ModLoader::Fabric { version: ver },
            Self::Forge => ModLoader::Forge { version: ver },
            Self::NeoForge => ModLoader::NeoForge { version: ver },
        }
    }
}

/// UI selector enum for proxy modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyModeChoice {
    None,
    System,
    Custom,
}

impl ProxyModeChoice {
    pub const ALL: [Self; 3] = [Self::None, Self::System, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Нет",
            Self::System => "Системный",
            Self::Custom => "Свой HTTP / SOCKS5",
        }
    }
}

/// State for the "+ Новая сборка" modal dialog.
#[derive(Debug, Clone)]
pub struct CreateInstanceForm {
    pub name: String,
    pub mc_version: String,
    pub show_snapshots: bool,
    pub loader: LoaderChoice,
    pub loader_version: String,
    pub memory_input: String,
    pub error: Option<String>,
}

impl Default for CreateInstanceForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            mc_version: "1.21.4".to_string(),
            show_snapshots: false,
            loader: LoaderChoice::Vanilla,
            loader_version: String::new(),
            memory_input: String::new(),
            error: None,
        }
    }
}

/// Editable fields for the currently selected instance.
#[derive(Debug, Clone)]
pub struct InstanceEditorForm {
    pub instance_id: String,
    pub name: String,
    pub mc_version: String,
    pub show_snapshots: bool,
    pub loader: LoaderChoice,
    pub loader_version: String,
    pub use_custom_memory: bool,
    pub memory_mb: u32,
    pub memory_input: String,
    pub jvm_args_input: String,
    pub java_path_input: String,
    pub prefer_discrete_gpu: bool,
}

impl InstanceEditorForm {
    pub fn from_instance(inst: &InstanceConfig, global_memory_mb: u32) -> Self {
        let (loader, loader_version) = LoaderChoice::from_loader(&inst.loader);
        let (use_custom_memory, memory_mb) = match inst.memory_mb {
            Some(mb) => (true, mb),
            None => (false, global_memory_mb),
        };
        Self {
            instance_id: inst.id.clone(),
            name: inst.name.clone(),
            mc_version: inst.mc_version.clone(),
            show_snapshots: false,
            loader,
            loader_version,
            use_custom_memory,
            memory_mb,
            memory_input: memory_mb.to_string(),
            jvm_args_input: inst.jvm_args.join(" "),
            java_path_input: inst
                .java_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            prefer_discrete_gpu: inst.prefer_discrete_gpu,
        }
    }
}

/// Editable copy of [`AppConfig`] in the Settings tab.
#[derive(Debug, Clone)]
pub struct SettingsForm {
    pub default_memory_mb: u32,
    pub default_memory_input: String,
    pub max_concurrent_downloads: u32,
    pub auto_optimize_new_instances: bool,
    pub proxy_mode: ProxyModeChoice,
    pub proxy_url: String,
    pub curseforge_api_key: String,
    pub show_curseforge_key: bool,
    pub mirror_mojang_meta: String,
    pub mirror_mojang_assets: String,
    pub mirror_mojang_libraries: String,
    pub mirror_modrinth_api: String,
    pub mirror_modrinth_cdn: String,
    pub mirror_curseforge_api: String,
    pub mirror_adoptium_api: String,
}

impl SettingsForm {
    pub fn from_config(cfg: &AppConfig) -> Self {
        let (proxy_mode, proxy_url) = match &cfg.proxy {
            ProxyConfig::None => (ProxyModeChoice::None, String::new()),
            ProxyConfig::System => (ProxyModeChoice::System, String::new()),
            ProxyConfig::Custom { url } => (ProxyModeChoice::Custom, url.clone()),
        };

        Self {
            default_memory_mb: cfg.default_memory_mb,
            default_memory_input: cfg.default_memory_mb.to_string(),
            max_concurrent_downloads: cfg.max_concurrent_downloads.clamp(1, 32) as u32,
            auto_optimize_new_instances: cfg.auto_optimize_new_instances,
            proxy_mode,
            proxy_url,
            curseforge_api_key: cfg.curseforge_api_key.clone().unwrap_or_default(),
            show_curseforge_key: false,
            mirror_mojang_meta: cfg.mirrors.mojang_meta.clone().unwrap_or_default(),
            mirror_mojang_assets: cfg.mirrors.mojang_assets.clone().unwrap_or_default(),
            mirror_mojang_libraries: cfg.mirrors.mojang_libraries.clone().unwrap_or_default(),
            mirror_modrinth_api: cfg.mirrors.modrinth_api.clone().unwrap_or_default(),
            mirror_modrinth_cdn: cfg.mirrors.modrinth_cdn.clone().unwrap_or_default(),
            mirror_curseforge_api: cfg.mirrors.curseforge_api.clone().unwrap_or_default(),
            mirror_adoptium_api: cfg.mirrors.adoptium_api.clone().unwrap_or_default(),
        }
    }
}

fn opt_trimmed(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// All UI events processed by [`KosterApp::update`].
#[derive(Debug, Clone)]
pub enum Message {
    SelectTab(Tab),
    DismissBanner,
    OpenExternalUrl(String),

    // Background hardware & metadata fetching
    HardwareDetected(HardwareProfile),
    McVersionsLoaded(std::result::Result<(Vec<String>, Vec<String>), String>),
    RequestLoaderVersions(LoaderChoice, String),
    LoaderVersionsLoaded {
        loader: LoaderChoice,
        mc_version: String,
        result: std::result::Result<Vec<String>, String>,
    },

    // Instances list, 2-level detail navigation, launch, optimization, folder
    OpenInstanceDetail(String),
    BackToInstancesGrid,
    QuickLaunchInstance(String),
    SelectInstanceDetailTab(InstanceDetailTab),
    InstanceContentKindSelected(ContentKind),
    InstanceContentFilterChanged(String),
    OpenCatalogForSelected(ContentKind),
    OpenInstanceContentFromCatalog,
    OpenInstanceModsContent,
    LaunchSelectedInstance,
    StopActiveLaunch,
    LaunchEvent(LaunchEvent),
    OpenInstanceFolder,
    OptimizeSelectedInstance,
    OptimizationModsFinished {
        prefix_summary: Option<String>,
        result: std::result::Result<OptimizationModsReport, String>,
    },
    RevertSelectedOptimization,

    // Catalog & Mods tab
    CatalogInstancePicked(String),
    CatalogKindSelected(ContentKind),
    CatalogSourceSelected(CatalogSourceFilter),
    CatalogSortSelected(CatalogSort),
    CatalogCategorySelected(CatalogCategory),
    CatalogQueryChanged(String),
    CatalogSearchSubmit,
    CatalogLoadMore,
    CatalogSearchCompleted {
        request_id: u64,
        append: bool,
        result: std::result::Result<(Vec<ModSearchHit>, u64), String>,
    },
    CatalogInstallHit(ModSearchHit),
    CancelModInstall(String),
    ModInstallEvent(ModInstallEvent),
    DismissRestrictedBanner,
    DismissSlowCdnHint,
    ToggleAutoTranslateRu,
    CatalogSummaryTranslated {
        key: String,
        translated: String,
    },
    OpenContentFolder,
    SwitchSelectedToFabric,
    ToggleInstalledContent(String),
    RemoveInstalledContent(String),
    InstallSkinsModPreset,
    SkinsPresetFinished(std::result::Result<InstallModOutcome, String>),

    // Cached images (icons & gallery)
    ImageLoaded {
        url: String,
        bytes: Option<Vec<u8>>,
    },

    // Project Details page
    OpenProjectDetails(ModSearchHit),
    OpenProjectById {
        source: ModSource,
        project_id: String,
        title: String,
    },
    CloseProjectDetails,
    ProjectDetailsLoaded {
        request_id: u64,
        result: std::result::Result<ProjectDetails, String>,
    },
    ProjectBodyTranslated {
        request_id: u64,
        translated_md: String,
    },
    ToggleProjectTranslation,
    ProjectVersionsLoaded {
        request_id: u64,
        result: std::result::Result<Vec<ProjectVersionItem>, String>,
    },
    ToggleProjectAllVersions(bool),
    ProjectSubTabSelected(ProjectSubTab),
    VersionChannelSelected(VersionChannelFilter),
    ToggleVersionChangelog(ProjectVersionItem),
    ChangelogLoaded {
        request_id: u64,
        version_id: String,
        result: std::result::Result<String, String>,
    },
    InstallSpecificVersion(ProjectVersionItem),
    InstallProjectLatest,
    GalleryPrev,
    GalleryNext,

    // Batch updates
    CheckUpdates,
    UpdatesChecked(std::result::Result<Vec<ModUpdateCandidate>, String>),
    ApplySingleUpdate(ModUpdateCandidate),
    SingleUpdateCompleted {
        installed_filename: String,
        outcome: CatalogInstallOutcome,
    },
    ApplyAllUpdates,
    AllUpdatesCompleted {
        updated_filenames: Vec<String>,
        updated_count: usize,
        errors: Vec<String>,
    },

    // Create modal
    OpenCreateModal,
    CloseCreateModal,
    CreateNameChanged(String),
    CreateMcVersionPicked(String),
    CreateShowSnapshotsToggled(bool),
    CreateLoaderSelected(LoaderChoice),
    CreateLoaderVersionPicked(String),
    CreateMemoryChanged(String),
    SubmitCreateInstance,

    // Instance detail editor
    EditNameChanged(String),
    EditMcVersionPicked(String),
    EditShowSnapshotsToggled(bool),
    EditLoaderSelected(LoaderChoice),
    EditLoaderVersionPicked(String),
    EditCustomMemoryToggled(bool),
    EditMemorySliderChanged(u32),
    EditMemoryInputChanged(String),
    EditJvmArgsChanged(String),
    EditJavaPathChanged(String),
    EditPreferDiscreteGpuToggled(bool),
    SaveInstanceEdits,

    // Duplicate & delete
    OpenDuplicatePanel,
    CancelDuplicatePanel,
    DuplicateNameChanged(String),
    ConfirmDuplicateInstance,
    RequestDeleteInstance(String),
    CancelDeleteInstance,
    ConfirmDeleteInstance,

    // Console
    ClearConsoleLogs,
    CopyConsoleLogs,

    // Accounts (Offline + Ely.by)
    OfflineUsernameChanged(String),
    AddOfflineAccount,
    SelectActiveAccount(Uuid),
    DeleteAccount(Uuid),
    ElyByUsernameChanged(String),
    ElyByPasswordChanged(String),
    ElyByTotpChanged(String),
    SubmitElyByLogin,
    ElyByLoginCompleted(ElyByAuthOutcome),

    // Settings
    SettingsMemorySliderChanged(u32),
    SettingsMemoryInputChanged(String),
    SettingsAutoPickRam,
    SettingsAutoOptimizeToggled(bool),
    SettingsDownloadsChanged(u32),
    SettingsProxyModeSelected(ProxyModeChoice),
    SettingsProxyUrlChanged(String),
    SettingsCurseForgeKeyChanged(String),
    ToggleCurseForgeKeyVisibility,
    SettingsMirrorMojangMetaChanged(String),
    SettingsMirrorMojangAssetsChanged(String),
    SettingsMirrorMojangLibrariesChanged(String),
    SettingsMirrorModrinthChanged(String),
    SettingsMirrorModrinthCdnChanged(String),
    SettingsMirrorCurseForgeChanged(String),
    SettingsMirrorAdoptiumChanged(String),
    SaveSettings,
    ResetSettingsForm,

    // Custom Instance Icons (Sprint 4.7)
    PickInstanceIcon,
    InstanceIconPicked(Option<PathBuf>),
    ClearInstanceIcon,

    // Instance Worlds Tab (Sprint 4.7)
    RefreshInstanceWorlds,
    PickWorldZipForSelected,
    PickWorldFolderForSelected,
    WorldImportCompleted {
        target_instance_id: String,
        result: std::result::Result<String, String>,
    },
    OpenSavesFolder,
    OpenWorldFolder(PathBuf),
    RequestDeleteWorld(String),
    CancelDeleteWorld,
    ConfirmDeleteWorld,

    // Modpacks Storefront & Installer (Sprint 4.7)
    ModpackMcFilterPicked(String),
    ModpackLoaderFilterPicked(ModpackLoaderFilter),
    CancelModpackInstall,
    ModpackInstallEvent(ModpackInstallEvent),

    // Prism-style Manual CurseForge Downloads Modal (Sprint 4.7)
    CloseManualDownloadsModal,
    ManualOpenBatchInBrowser,
    ManualPickupDefaultDownloads,
    ManualPickupCustomFolder,
    ManualPickupCustomFolderPicked(Option<PathBuf>),
    ManualPickupFinished(std::result::Result<ManualPickupResult, String>),

    // Import Wizard Modal (Sprint 4.7)
    OpenImportModal(ImportTab),
    CloseImportModal,
    SelectImportTab(ImportTab),
    ScanExternalLaunchers,
    ExternalLaunchersScanned(ExternalDiscovery),
    PickCustomLauncherFolder,
    CustomLauncherFolderPicked(Option<PathBuf>),
    CustomLauncherInspected(std::result::Result<Box<ExternalProfile>, String>),
    ImportProfileNameChanged(usize, String),
    ImportProfileMcChanged(usize, String),
    ImportProfileLoaderSelected(usize, LoaderChoice),
    ImportProfileToggleMods(usize, bool),
    ImportProfileToggleSaves(usize, bool),
    ImportProfileToggleResourcepacks(usize, bool),
    ImportProfileToggleShaderpacks(usize, bool),
    ImportProfileToggleConfig(usize, bool),
    ImportProfileToggleOptions(usize, bool),
    SubmitImportProfile(usize),
    ImportProfileFinished {
        idx: usize,
        result: std::result::Result<Box<InstanceConfig>, String>,
    },
    ImportWorldTargetPicked(String),
    ImportExternalWorld(Box<ExternalWorld>),
    ImportExternalWorldFinished {
        key: String,
        result: std::result::Result<String, String>,
    },
    PickModpackFile,
    ModpackFilePicked(Option<PathBuf>),
    ModpackFileInspected {
        path: PathBuf,
        result: std::result::Result<Box<ModpackPreview>, String>,
    },
    ImportModpackNameChanged(String),
    SubmitImportModpackFile,
    ImportMapPickZip,
    ImportMapPickFolder,
}

/// Root GUI application state for Koster.
pub struct KosterApp {
    pub paths: KosterPaths,
    pub instance_manager: InstanceManager,
    pub config: AppConfig,
    /// Shared HTTP/2 connection-pooled client rebuilt only when network settings change.
    pub http: Arc<HttpClient>,
    pub accounts: AccountStore,
    pub instances: Vec<InstanceConfig>,
    pub instance_card_meta: HashMap<String, InstanceCardMeta>,
    pub instance_icons: HashMap<String, CachedImage>,
    pub instance_worlds: Vec<InstanceWorldEntry>,
    pub world_icons: HashMap<PathBuf, CachedImage>,
    pub confirm_delete_world: Option<String>,
    pub selected_instance_id: Option<String>,
    pub instance_view_mode: InstanceViewMode,
    pub instance_detail_tab: InstanceDetailTab,
    pub instance_content_filter: String,
    pub active_tab: Tab,
    pub banner: Option<StatusBanner>,

    // Host hardware profile detected asynchronously on boot
    pub hardware: Option<HardwareProfile>,
    pub selected_opt_backup: Option<OptimizationBackup>,

    // Catalog & Mods tab state
    pub catalog_kind: ContentKind,
    pub catalog_source: CatalogSourceFilter,
    pub catalog_sort: CatalogSort,
    pub catalog_category: CatalogCategory,
    pub catalog_query: String,
    pub catalog_hits: Vec<ModSearchHit>,
    pub catalog_total_hits: u64,
    pub catalog_offset: u32,
    pub catalog_loading: bool,
    pub catalog_request_seq: u64,
    /// Modpacks storefront filters (independent of any selected instance).
    pub modpack_mc_filter: String,
    pub modpack_loader_filter: ModpackLoaderFilter,
    /// Active modpack installation stream (from catalog or local archive).
    pub active_modpack_install: Option<ActiveModpackInstall>,
    /// Prism-style manual CurseForge downloads modal.
    pub pending_manual_modal: Option<PendingManualModalState>,
    /// 3-tab Import Wizard modal.
    pub show_import_modal: bool,
    pub import_state: ImportWizardState,
    /// Per-project active installations (key = `project_key(source, id)`) enabling parallel installs.
    pub installing_projects: HashMap<String, ActiveModInstall>,
    pub restricted_mod_banner: Option<(String, String)>,
    pub slow_cdn_hint: bool,
    pub translated_summaries: HashMap<String, String>,
    pub installed_content: Vec<InstalledModEntry>,
    pub installed_conflicts: Vec<ModConflict>,
    pub mods_preset_busy: bool,

    // Cached images (icons + gallery screenshots) with retry counter (no permanent session ban)
    pub image_cache: HashMap<String, CachedImage>,
    pub image_loading: HashSet<String>,
    pub image_retry_counts: HashMap<String, u8>,

    // Full Project Details page
    pub active_project: Option<ProjectPageState>,
    pub project_request_seq: u64,

    // Batch updates state (Installed sub-tab)
    pub available_updates: HashMap<String, ModUpdateCandidate>,
    pub updates_checking: bool,
    pub updates_checked_once: bool,
    pub updating_filename: Option<String>,
    pub updating_all: bool,

    // Launch & console state
    pub process_state: ProcessState,
    pub launch_cancel: Option<LaunchCancelToken>,
    pub active_launch_instance_id: Option<String>,
    pub active_launch_instance_name: String,
    pub console_logs: VecDeque<LogEntry>,

    // Mojang / Loader version dropdown caches
    pub mc_releases: Vec<String>,
    pub mc_all_versions: Vec<String>,
    pub mc_versions_loading: bool,
    pub loader_versions: Vec<String>,
    pub loader_versions_key: Option<(LoaderChoice, String)>,
    pub loader_versions_loading: bool,

    // Create / edit / duplicate / delete instance UI state
    pub show_create_modal: bool,
    pub create_form: CreateInstanceForm,
    pub editor: Option<InstanceEditorForm>,
    pub show_duplicate_panel: bool,
    pub duplicate_name_input: String,
    pub confirm_delete_id: Option<String>,

    // Accounts UI state
    pub new_offline_username: String,
    pub elyby_username: String,
    pub elyby_password: String,
    pub elyby_totp: String,
    pub elyby_needs_2fa: bool,
    pub elyby_loading: bool,

    // Settings form
    pub settings_form: SettingsForm,
}

impl KosterApp {
    pub fn boot() -> (Self, Task<Message>) {
        let mut init_error: Option<String> = None;

        let paths = match KosterPaths::system() {
            Ok(p) => p,
            Err(err) => {
                error!(error = %err, "Failed to resolve OS project directories; using fallback");
                init_error = Some(format!("Не удалось определить системные папки: {err}"));
                KosterPaths::from_root(std::env::temp_dir().join("koster-launcher"))
            }
        };

        if let Err(err) = paths.ensure_base_dirs() {
            error!(error = %err, "Failed to create base Koster directories");
            init_error = Some(format!("Ошибка создания рабочих директорий: {err}"));
        }

        let config = match AppConfig::load(&paths) {
            Ok(c) => c,
            Err(err) => {
                warn!(error = %err, "Failed to load config.json; using defaults");
                init_error = Some(format!("Не удалось прочитать config.json: {err}"));
                AppConfig::default()
            }
        };

        let accounts = match AccountStore::load(&paths) {
            Ok(a) => a,
            Err(err) => {
                warn!(error = %err, "Failed to load accounts.json; using empty store");
                init_error = Some(format!("Не удалось прочитать accounts.json: {err}"));
                AccountStore::default()
            }
        };

        let instance_manager = InstanceManager::new(paths.clone());
        let instances = match instance_manager.list() {
            Ok(list) => list,
            Err(err) => {
                warn!(error = %err, "Failed to list instances");
                init_error = Some(format!("Не удалось загрузить список сборок: {err}"));
                Vec::new()
            }
        };

        let selected_instance_id = config
            .last_selected_instance
            .as_ref()
            .filter(|id| instances.iter().any(|i| &i.id == *id))
            .cloned()
            .or_else(|| instances.first().map(|i| i.id.clone()));

        let selected_opt_backup = selected_instance_id
            .as_deref()
            .and_then(|id| load_optimization_backup(&instance_manager, id));

        let instance_card_meta = compute_all_instance_card_meta(&instance_manager, &instances);
        let instance_icons = load_all_instance_icons(&instance_manager, &instances);
        let (instance_worlds, world_icons) = selected_instance_id
            .as_deref()
            .map(|id| load_instance_worlds_and_icons(&instance_manager, id))
            .unwrap_or_default();

        let http = Arc::new(build_http_client(&config));

        let installed_content = selected_instance_id
            .as_deref()
            .and_then(|id| list_installed_content(&instance_manager, id, ContentKind::Mods).ok())
            .unwrap_or_default();
        let installed_conflicts = analyze_installed_conflicts(&installed_content);

        let editor = selected_instance_id
            .as_deref()
            .and_then(|id| instances.iter().find(|i| i.id == id))
            .map(|inst| InstanceEditorForm::from_instance(inst, config.default_memory_mb));

        let initial_loader_task = editor
            .as_ref()
            .filter(|ed| ed.loader != LoaderChoice::Vanilla)
            .map(|ed| spawn_fetch_loader_versions(Arc::clone(&http), ed.loader, ed.mc_version.clone()));

        let settings_form = SettingsForm::from_config(&config);
        let banner = init_error.map(|message| StatusBanner {
            tone: BannerTone::Error,
            message,
        });

        let mut startup_tasks = vec![
            spawn_detect_hardware(),
            spawn_fetch_mc_versions(Arc::clone(&http), &paths),
        ];
        let mut initial_loader_key = None;
        let mut initial_loader_loading = false;
        if let Some(task) = initial_loader_task
            && let Some(ed) = editor.as_ref()
        {
            initial_loader_key = Some((ed.loader, ed.mc_version.clone()));
            initial_loader_loading = true;
            startup_tasks.push(task);
        }

        let app = Self {
            paths,
            instance_manager,
            config,
            http,
            accounts,
            instances,
            instance_card_meta,
            instance_icons,
            instance_worlds,
            world_icons,
            confirm_delete_world: None,
            selected_instance_id,
            instance_view_mode: InstanceViewMode::Grid,
            instance_detail_tab: InstanceDetailTab::Content,
            instance_content_filter: String::new(),
            active_tab: Tab::Instances,
            banner,
            hardware: None,
            selected_opt_backup,
            catalog_kind: ContentKind::Mods,
            catalog_source: CatalogSourceFilter::All,
            catalog_sort: CatalogSort::Downloads,
            catalog_category: CatalogCategory::All,
            catalog_query: String::new(),
            catalog_hits: Vec::new(),
            catalog_total_hits: 0,
            catalog_offset: 0,
            catalog_loading: false,
            catalog_request_seq: 0,
            modpack_mc_filter: String::new(),
            modpack_loader_filter: ModpackLoaderFilter::Any,
            active_modpack_install: None,
            pending_manual_modal: None,
            show_import_modal: false,
            import_state: ImportWizardState::default(),
            installing_projects: HashMap::new(),
            restricted_mod_banner: None,
            slow_cdn_hint: false,
            translated_summaries: HashMap::new(),
            installed_content,
            installed_conflicts,
            mods_preset_busy: false,
            image_cache: HashMap::new(),
            image_loading: HashSet::new(),
            image_retry_counts: HashMap::new(),
            active_project: None,
            project_request_seq: 0,
            available_updates: HashMap::new(),
            updates_checking: false,
            updates_checked_once: false,
            updating_filename: None,
            updating_all: false,
            process_state: ProcessState::Idle,
            launch_cancel: None,
            active_launch_instance_id: None,
            active_launch_instance_name: String::new(),
            console_logs: VecDeque::with_capacity(256),
            mc_releases: Vec::new(),
            mc_all_versions: Vec::new(),
            mc_versions_loading: true,
            loader_versions: vec![LOADER_AUTO_OPTION.to_string()],
            loader_versions_key: initial_loader_key,
            loader_versions_loading: initial_loader_loading,
            show_create_modal: false,
            create_form: CreateInstanceForm::default(),
            editor,
            show_duplicate_panel: false,
            duplicate_name_input: String::new(),
            confirm_delete_id: None,
            new_offline_username: String::new(),
            elyby_username: String::new(),
            elyby_password: String::new(),
            elyby_totp: String::new(),
            elyby_needs_2fa: false,
            elyby_loading: false,
            settings_form,
        };

        (app, Task::batch(startup_tasks))
    }

    pub fn title(&self) -> String {
        match self.active_tab {
            Tab::Instances => "Костёр — Сборки".to_string(),
            Tab::Mods => "Костёр — Каталог".to_string(),
            Tab::Console => "Костёр — Консоль".to_string(),
            Tab::Accounts => "Костёр — Аккаунты".to_string(),
            Tab::Settings => "Костёр — Настройки".to_string(),
        }
    }

    pub fn theme(&self) -> Theme {
        theme::koster_theme()
    }

    pub fn is_launch_active(&self) -> bool {
        self.launch_cancel.is_some()
            || matches!(
                self.process_state,
                ProcessState::Preparing { .. } | ProcessState::Running { .. }
            )
    }

    pub fn active_account(&self) -> Option<&Account> {
        let id = self.config.active_account_id?;
        self.accounts.get(id)
    }

    pub fn selected_instance(&self) -> Option<&InstanceConfig> {
        let id = self.selected_instance_id.as_deref()?;
        self.instances.iter().find(|i| i.id == id)
    }

    pub fn installed_entry_for_project(
        &self,
        source: ModSource,
        project_id: &str,
        slug: &str,
    ) -> Option<&InstalledModEntry> {
        self.installed_content.iter().find(|entry| {
            let Some(meta) = &entry.meta else {
                return false;
            };
            if meta.source != source {
                return false;
            }
            let id_match = !project_id.is_empty()
                && meta
                    .project_id
                    .as_deref()
                    .is_some_and(|pid| pid.eq_ignore_ascii_case(project_id));
            let slug_match = !slug.is_empty()
                && meta
                    .slug
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(slug));
            id_match || slug_match
        })
    }

    pub fn is_catalog_hit_installed(&self, hit: &ModSearchHit) -> bool {
        self.installed_entry_for_project(hit.source, &hit.id, &hit.slug)
            .is_some()
    }

    pub fn is_dependency_installed(&self, source: ModSource, dep: &ModDependencyInfo) -> bool {
        if self
            .installed_entry_for_project(source, &dep.project_id, &dep.project_id)
            .is_some_and(|entry| entry.enabled)
        {
            return true;
        }
        // Fallback match by resolved title among ENABLED entries only (ignores `.jar.disabled`)
        if let Some(title) = dep.resolved_title.as_deref() {
            let needle = title.trim().to_ascii_lowercase();
            let compact = needle.replace(' ', "");
            if needle.len() >= 4 {
                return self.installed_content.iter().filter(|e| e.enabled).any(|entry| {
                    let fname_low = entry.filename.to_ascii_lowercase();
                    let name_low = entry
                        .meta
                        .as_ref()
                        .map(|m| m.name.to_ascii_lowercase())
                        .unwrap_or_default();
                    fname_low.contains(&compact)
                        || name_low == needle
                        || name_low.contains(&needle)
                });
            }
        }
        false
    }

    pub fn is_instance_running_or_preparing(&self, instance_id: &str) -> bool {
        self.is_launch_active()
            && self.active_launch_instance_id.as_deref() == Some(instance_id)
    }

    pub fn is_selected_optimized_up_to_date(&self) -> bool {
        self.selected_instance()
            .zip(self.selected_opt_backup.as_ref())
            .is_some_and(|(inst, bak)| bak.is_up_to_date_for(inst))
    }

    pub fn selected_content_counts(&self) -> (usize, usize, usize) {
        self.selected_instance_id
            .as_deref()
            .and_then(|id| self.instance_card_meta.get(id))
            .map(|m| (m.mods_count, m.resourcepacks_count, m.shaders_count))
            .unwrap_or((0, 0, 0))
    }

    pub fn selected_worlds_count(&self) -> usize {
        self.instance_worlds.len()
    }

    pub fn modpack_mc_filter_options(&self) -> Vec<String> {
        let mut opts = Vec::with_capacity(self.mc_releases.len() + 1);
        opts.push(MODPACK_MC_ANY_OPTION.to_string());
        if self.mc_releases.is_empty() {
            for v in ["26.4", "1.21.4", "1.21.1", "1.20.1", "1.19.2", "1.12.2"] {
                opts.push(v.to_string());
            }
        } else {
            opts.extend(self.mc_releases.iter().take(40).cloned());
        }
        let cur = self.modpack_mc_filter.trim();
        if !cur.is_empty() && !opts.iter().any(|o| o == cur) {
            opts.insert(1, cur.to_string());
        }
        opts
    }

    fn ensure_instance_content_kind(&mut self) {
        if self.catalog_kind == ContentKind::Modpacks {
            self.catalog_kind = ContentKind::Mods;
            self.available_updates.clear();
            self.updates_checked_once = false;
        }
    }

    fn reload_instance_icons(&mut self) {
        self.instance_icons = load_all_instance_icons(&self.instance_manager, &self.instances);
    }

    fn refresh_instance_worlds(&mut self) {
        self.confirm_delete_world = None;
        let (worlds, icons) = self
            .selected_instance_id
            .as_deref()
            .map(|id| load_instance_worlds_and_icons(&self.instance_manager, id))
            .unwrap_or_default();
        self.instance_worlds = worlds;
        self.world_icons = icons;
        if let Some(id) = &self.selected_instance_id
            && let Some(meta) = self.instance_card_meta.get_mut(id)
        {
            meta.worlds_count = self.instance_worlds.len();
        }
    }

    pub fn active_install_for(
        &self,
        source: ModSource,
        project_id: &str,
    ) -> Option<&ActiveModInstall> {
        let key = project_key(source, project_id);
        self.installing_projects.get(&key)
    }

    pub fn candidate_conflicts_for_hit(&self, hit: &ModSearchHit) -> Vec<ModConflict> {
        if hit.kind != ContentKind::Mods {
            return Vec::new();
        }
        check_candidate_conflicts(&hit.id, &hit.slug, &hit.title, &[], &self.installed_content)
    }

    pub fn candidate_conflicts_for_project(&self, proj: &ProjectPageState) -> Vec<ModConflict> {
        if proj.kind != ContentKind::Mods {
            return Vec::new();
        }
        let mut incompat_ids: Vec<String> = Vec::new();
        for ver in &proj.versions {
            for dep in &ver.dependencies {
                if dep.kind == koster_core::DependencyKind::Incompatible
                    && !incompat_ids.contains(&dep.project_id)
                {
                    incompat_ids.push(dep.project_id.clone());
                }
            }
        }
        check_candidate_conflicts(
            &proj.id,
            &proj.slug,
            &proj.title,
            &incompat_ids,
            &self.installed_content,
        )
    }

    pub fn display_summary_for_hit<'a>(&'a self, hit: &'a ModSearchHit) -> &'a str {
        if self.config.auto_translate_ru {
            let key = project_key(hit.source, &hit.id);
            if let Some(tr) = self.translated_summaries.get(&key) {
                return tr.as_str();
            }
        }
        &hit.description
    }

    pub fn display_summary_for_project<'a>(
        &'a self,
        proj: &'a ProjectPageState,
        details: &'a ProjectDetails,
    ) -> &'a str {
        if self.config.auto_translate_ru {
            let key = project_key(proj.source, &proj.id);
            if let Some(tr) = self.translated_summaries.get(&key) {
                return tr.as_str();
            }
        }
        &details.summary
    }

    pub fn enqueue_images(&mut self, urls: Vec<String>, max_bytes: usize) -> Task<Message> {
        let mut to_fetch = Vec::new();
        for raw in urls {
            let url = raw.trim().to_string();
            if url.is_empty()
                || self.image_cache.contains_key(&url)
                || self.image_loading.contains(&url)
                || self
                    .image_retry_counts
                    .get(&url)
                    .copied()
                    .unwrap_or(0)
                    >= MAX_IMAGE_RETRIES
            {
                continue;
            }
            self.image_loading.insert(url.clone());
            to_fetch.push(url);
        }

        if to_fetch.is_empty() {
            return Task::none();
        }

        spawn_fetch_images(Arc::clone(&self.http), self.paths.clone(), to_fetch, max_bytes)
    }

    fn enqueue_installed_icons(&mut self) -> Task<Message> {
        let urls: Vec<String> = self
            .installed_content
            .iter()
            .filter_map(|e| e.meta.as_ref()?.icon_url.clone())
            .collect();
        self.enqueue_images(urls, MAX_ICON_BYTES)
    }

    fn enqueue_summary_translations(&self, hits: &[ModSearchHit]) -> Task<Message> {
        if !self.config.auto_translate_ru {
            return Task::none();
        }
        let items: Vec<(String, String)> = hits
            .iter()
            .filter_map(|h| {
                let desc = h.description.trim();
                if desc.is_empty() || is_predominantly_cyrillic(desc) {
                    return None;
                }
                let key = project_key(h.source, &h.id);
                if self.translated_summaries.contains_key(&key) {
                    return None;
                }
                Some((key, desc.to_string()))
            })
            .collect();

        if items.is_empty() {
            return Task::none();
        }

        spawn_translate_summaries(Arc::clone(&self.http), self.paths.clone(), items)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_project_page(
        &mut self,
        source: ModSource,
        kind: ContentKind,
        id: String,
        slug: String,
        title: String,
        author_hint: String,
        icon_url: Option<String>,
        website_url_hint: String,
    ) -> Task<Message> {
        let (mc_version, loader) = if kind == ContentKind::Modpacks {
            (
                self.modpack_mc_filter.clone(),
                self.modpack_loader_filter.to_mod_loader(),
            )
        } else {
            let Some(inst) = self.selected_instance().cloned() else {
                return Task::none();
            };
            (inst.mc_version, inst.loader)
        };

        self.project_request_seq = self.project_request_seq.wrapping_add(1);
        let request_id = self.project_request_seq;

        let icon_tasks = icon_url
            .clone()
            .map(|u| self.enqueue_images(vec![u], MAX_ICON_BYTES))
            .unwrap_or_else(Task::none);

        self.active_project = Some(ProjectPageState {
            request_id,
            source,
            kind,
            id: id.clone(),
            slug: slug.clone(),
            title: title.clone(),
            author_hint: author_hint.clone(),
            icon_url,
            website_url_hint,
            details: None,
            details_error: None,
            body_markdown_original: Vec::new(),
            body_markdown_ru: None,
            translating_body: false,
            show_translated_body: self.config.auto_translate_ru,
            versions: Vec::new(),
            versions_error: None,
            include_all_mc_versions: kind == ContentKind::Modpacks && mc_version.trim().is_empty(),
            loading_details: true,
            loading_versions: true,
            active_subtab: ProjectSubTab::Description,
            channel_filter: VersionChannelFilter::All,
            expanded_changelogs: HashMap::new(),
            loading_changelog_id: None,
            gallery_index: 0,
        });

        let details_task = spawn_fetch_project_details(
            request_id,
            Arc::clone(&self.http),
            self.config.clone(),
            source,
            id.clone(),
            author_hint,
            kind,
        );
        let versions_task = spawn_fetch_project_versions(
            request_id,
            Arc::clone(&self.http),
            self.config.clone(),
            source,
            id,
            mc_version,
            loader,
            kind,
            kind == ContentKind::Modpacks && self.modpack_mc_filter.trim().is_empty(),
        );

        Task::batch(vec![icon_tasks, details_task, versions_task])
    }

    pub fn mc_version_options(&self, current: &str, show_snapshots: bool) -> Vec<String> {
        let source = if show_snapshots {
            &self.mc_all_versions
        } else {
            &self.mc_releases
        };

        let mut opts = if source.is_empty() {
            vec![
                "26.4".to_string(),
                "1.21.4".to_string(),
                "1.20.1".to_string(),
                "1.19.2".to_string(),
                "1.12.2".to_string(),
            ]
        } else {
            source.clone()
        };

        let trimmed = current.trim();
        if !trimmed.is_empty() && !opts.iter().any(|v| v == trimmed) {
            opts.insert(0, trimmed.to_string());
        }
        opts
    }

    pub fn loader_version_options(&self, current: &str) -> Vec<String> {
        let mut opts = self.loader_versions.clone();
        if opts.is_empty() || opts[0] != LOADER_AUTO_OPTION {
            opts.insert(0, LOADER_AUTO_OPTION.to_string());
        }
        let trimmed = current.trim();
        if !trimmed.is_empty() && !opts.iter().any(|v| v == trimmed) {
            opts.insert(1, trimmed.to_string());
        }
        opts
    }

    fn set_banner(&mut self, tone: BannerTone, message: impl Into<String>) {
        self.banner = Some(StatusBanner {
            tone,
            message: message.into(),
        });
    }

    fn push_log(&mut self, is_stderr: bool, line: String) {
        if self.console_logs.len() >= MAX_CONSOLE_LINES {
            self.console_logs.pop_front();
        }
        self.console_logs.push_back(LogEntry { is_stderr, line });
    }

    fn refresh_installed_content(&mut self) {
        if self.catalog_kind == ContentKind::Modpacks {
            self.installed_content.clear();
            self.installed_conflicts.clear();
        } else {
            self.installed_content = self
                .selected_instance_id
                .as_deref()
                .and_then(|id| {
                    list_installed_content(&self.instance_manager, id, self.catalog_kind).ok()
                })
                .unwrap_or_default();
            self.installed_conflicts = if self.catalog_kind == ContentKind::Mods {
                analyze_installed_conflicts(&self.installed_content)
            } else {
                Vec::new()
            };
        }
        self.selected_opt_backup = self
            .selected_instance_id
            .as_deref()
            .and_then(|id| load_optimization_backup(&self.instance_manager, id));

        if let Some(inst) = self.selected_instance().cloned() {
            let meta = compute_single_instance_card_meta(&self.instance_manager, &inst);
            self.instance_card_meta.insert(inst.id, meta);
        }
    }

    fn trigger_catalog_search(&mut self, append: bool) -> Task<Message> {
        let (mc_version, loader) = if self.catalog_kind == ContentKind::Modpacks {
            (
                self.modpack_mc_filter.clone(),
                self.modpack_loader_filter.to_mod_loader(),
            )
        } else {
            let Some(inst) = self.selected_instance().cloned() else {
                self.catalog_hits.clear();
                self.catalog_total_hits = 0;
                self.catalog_loading = false;
                return Task::none();
            };

            if self.catalog_kind.requires_loader() && matches!(inst.loader, ModLoader::Vanilla) {
                self.catalog_hits.clear();
                self.catalog_total_hits = 0;
                self.catalog_loading = false;
                return Task::none();
            }

            (inst.mc_version, inst.loader)
        };

        let offset = if append { self.catalog_offset } else { 0 };
        if !append {
            self.catalog_hits.clear();
            self.catalog_total_hits = 0;
            self.catalog_offset = 0;
        }

        self.catalog_request_seq = self.catalog_request_seq.wrapping_add(1);
        let request_id = self.catalog_request_seq;
        self.catalog_loading = true;

        spawn_catalog_search(
            request_id,
            append,
            Arc::clone(&self.http),
            self.config.clone(),
            self.catalog_query.clone(),
            mc_version,
            loader,
            self.catalog_kind,
            self.catalog_source,
            self.catalog_sort,
            self.catalog_category,
            CATALOG_PAGE_SIZE,
            offset,
        )
    }

    fn sync_editor_from_selection(&mut self) {
        self.show_duplicate_panel = false;
        self.confirm_delete_id = None;
        self.refresh_installed_content();
        self.refresh_instance_worlds();
        self.editor = self
            .selected_instance_id
            .as_deref()
            .and_then(|id| self.instances.iter().find(|i| i.id == id))
            .map(|inst| InstanceEditorForm::from_instance(inst, self.config.default_memory_mb));
    }

    fn maybe_fetch_loader_versions(
        &mut self,
        loader: LoaderChoice,
        mc_version: &str,
        force: bool,
    ) -> Task<Message> {
        if loader == LoaderChoice::Vanilla {
            return Task::none();
        }
        let trimmed = mc_version.trim();
        if trimmed.is_empty() {
            return Task::none();
        }
        let key = (loader, trimmed.to_string());
        if !force
            && self.loader_versions_key.as_ref() == Some(&key)
            && !self.loader_versions_loading
        {
            return Task::none();
        }

        self.loader_versions_key = Some(key);
        self.loader_versions_loading = true;
        self.loader_versions = vec![LOADER_AUTO_OPTION.to_string()];
        spawn_fetch_loader_versions(Arc::clone(&self.http), loader, trimmed.to_string())
    }

    fn reload_instances(&mut self, preferred_id: Option<String>) {
        match self.instance_manager.list() {
            Ok(list) => {
                self.instances = list;
                self.instance_card_meta =
                    compute_all_instance_card_meta(&self.instance_manager, &self.instances);
                self.reload_instance_icons();
                let next_selected = preferred_id
                    .filter(|id| self.instances.iter().any(|i| &i.id == id))
                    .or_else(|| {
                        self.selected_instance_id
                            .as_ref()
                            .filter(|id| self.instances.iter().any(|i| &i.id == *id))
                            .cloned()
                    })
                    .or_else(|| self.instances.first().map(|i| i.id.clone()));

                self.selected_instance_id = next_selected.clone();
                if self.config.last_selected_instance != next_selected {
                    let mut updated_cfg = self.config.clone();
                    updated_cfg.last_selected_instance = next_selected;
                    match updated_cfg.save(&self.paths) {
                        Ok(()) => self.config = updated_cfg,
                        Err(err) => {
                            warn!(error = %err, "Failed to persist last_selected_instance");
                        }
                    }
                }
                self.sync_editor_from_selection();
            }
            Err(err) => {
                error!(error = %err, "Failed to reload instances");
                self.set_banner(
                    BannerTone::Error,
                    format!("Не удалось обновить список сборок: {err}"),
                );
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                if tab == Tab::Instances && self.active_tab == Tab::Instances {
                    self.instance_view_mode = InstanceViewMode::Grid;
                    self.instance_card_meta =
                        compute_all_instance_card_meta(&self.instance_manager, &self.instances);
                }
                self.active_tab = tab;
                if tab == Tab::Settings {
                    self.settings_form = SettingsForm::from_config(&self.config);
                } else if tab == Tab::Instances {
                    self.ensure_instance_content_kind();
                    self.refresh_installed_content();
                    self.refresh_instance_worlds();
                    return self.enqueue_installed_icons();
                } else if tab == Tab::Mods {
                    if self.instances.is_empty() {
                        self.catalog_kind = ContentKind::Modpacks;
                    }
                    self.refresh_installed_content();
                    let icons_task = self.enqueue_installed_icons();
                    if self.active_project.is_some() {
                        return icons_task;
                    }
                    // Auto-load popular catalog items immediately on opening the Catalog tab
                    let search_task = self.trigger_catalog_search(false);
                    return Task::batch(vec![icons_task, search_task]);
                }
            }
            Message::DismissBanner => {
                self.banner = None;
            }
            Message::OpenExternalUrl(url) => {
                if let Err(err) = open_target_non_blocking(&url) {
                    self.set_banner(
                        BannerTone::Error,
                        format!("Не удалось открыть ссылку в браузере: {err}"),
                    );
                }
            }

            // ---- Background hardware & metadata ----
            Message::HardwareDetected(profile) => {
                info!(
                    cpu = %profile.cpu_brand,
                    ram_mb = profile.total_ram_mb,
                    gpus = profile.gpus.len(),
                    "Hardware profile loaded in GUI"
                );
                self.hardware = Some(profile);
            }
            Message::McVersionsLoaded(result) => {
                self.mc_versions_loading = false;
                match result {
                    Ok((releases, all_versions)) => {
                        if let Some(latest) = releases.first()
                            && self.create_form.name.is_empty()
                            && !self.show_create_modal
                        {
                            self.create_form.mc_version = latest.clone();
                        }
                        self.mc_releases = releases;
                        self.mc_all_versions = all_versions;
                    }
                    Err(err) => {
                        warn!(error = %err, "Failed to load Mojang version manifest in background");
                    }
                }
            }
            Message::RequestLoaderVersions(loader, mc_version) => {
                return self.maybe_fetch_loader_versions(loader, &mc_version, true);
            }
            Message::LoaderVersionsLoaded {
                loader,
                mc_version,
                result,
            } => {
                if self.loader_versions_key == Some((loader, mc_version.clone())) {
                    self.loader_versions_loading = false;
                    match result {
                        Ok(versions) => {
                            let mut opts = Vec::with_capacity(versions.len() + 1);
                            opts.push(LOADER_AUTO_OPTION.to_string());
                            opts.extend(versions);
                            self.loader_versions = opts;
                        }
                        Err(err) => {
                            warn!(
                                loader = loader.label(),
                                mc = %mc_version,
                                error = %err,
                                "Failed to fetch loader versions"
                            );
                            self.loader_versions = vec![LOADER_AUTO_OPTION.to_string()];
                        }
                    }
                }
            }

            // ---- Instances, 2-level detail, launch, optimization, folder ----
            Message::OpenInstanceDetail(id) => {
                let changed_instance = self.selected_instance_id.as_deref() != Some(id.as_str());
                self.selected_instance_id = Some(id.clone());
                self.instance_view_mode = InstanceViewMode::Detail;
                self.instance_detail_tab = InstanceDetailTab::Content;
                self.instance_content_filter.clear();
                self.ensure_instance_content_kind();
                if changed_instance {
                    self.active_project = None;
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                }
                let mut updated_cfg = self.config.clone();
                updated_cfg.last_selected_instance = Some(id);
                match updated_cfg.save(&self.paths) {
                    Ok(()) => self.config = updated_cfg,
                    Err(err) => {
                        warn!(error = %err, "Failed to save selected instance to config");
                    }
                }
                self.sync_editor_from_selection();
                let icons_task = self.enqueue_installed_icons();
                if let Some(ed) = self.editor.as_ref()
                    && ed.loader != LoaderChoice::Vanilla
                {
                    let loader = ed.loader;
                    let ver = ed.mc_version.clone();
                    let loader_task = self.maybe_fetch_loader_versions(loader, &ver, false);
                    return Task::batch(vec![icons_task, loader_task]);
                }
                return icons_task;
            }
            Message::BackToInstancesGrid => {
                self.instance_view_mode = InstanceViewMode::Grid;
                self.show_duplicate_panel = false;
                self.confirm_delete_id = None;
                self.instance_card_meta =
                    compute_all_instance_card_meta(&self.instance_manager, &self.instances);
            }
            Message::QuickLaunchInstance(id) => {
                if self.is_instance_running_or_preparing(&id) {
                    return self.update(Message::StopActiveLaunch);
                }
                if self.is_launch_active() {
                    return Task::none();
                }
                if self.selected_instance_id.as_deref() != Some(id.as_str()) {
                    self.selected_instance_id = Some(id.clone());
                    let mut updated_cfg = self.config.clone();
                    updated_cfg.last_selected_instance = Some(id);
                    if updated_cfg.save(&self.paths).is_ok() {
                        self.config = updated_cfg;
                    }
                    self.sync_editor_from_selection();
                }
                return self.update(Message::LaunchSelectedInstance);
            }
            Message::SelectInstanceDetailTab(tab) => {
                self.instance_detail_tab = tab;
                if tab == InstanceDetailTab::Content {
                    self.ensure_instance_content_kind();
                    self.refresh_installed_content();
                    return self.enqueue_installed_icons();
                } else if tab == InstanceDetailTab::Worlds {
                    self.refresh_instance_worlds();
                }
            }
            Message::InstanceContentKindSelected(kind) => {
                if self.catalog_kind != kind {
                    self.catalog_kind = kind;
                    if kind != ContentKind::Mods {
                        self.catalog_category = CatalogCategory::All;
                    }
                    self.instance_content_filter.clear();
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                    self.refresh_installed_content();
                    return self.enqueue_installed_icons();
                }
            }
            Message::InstanceContentFilterChanged(val) => {
                self.instance_content_filter = val;
            }
            Message::OpenCatalogForSelected(kind) => {
                self.active_tab = Tab::Mods;
                self.active_project = None;
                if self.catalog_kind != kind {
                    self.catalog_kind = kind;
                    if kind != ContentKind::Mods {
                        self.catalog_category = CatalogCategory::All;
                    }
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                }
                self.refresh_installed_content();
                let icons_task = self.enqueue_installed_icons();
                let search_task = self.trigger_catalog_search(false);
                return Task::batch(vec![icons_task, search_task]);
            }
            Message::OpenInstanceContentFromCatalog => {
                if self.selected_instance_id.is_some() {
                    self.active_tab = Tab::Instances;
                    self.instance_view_mode = InstanceViewMode::Detail;
                    self.instance_detail_tab = InstanceDetailTab::Content;
                    self.ensure_instance_content_kind();
                    self.refresh_installed_content();
                    return self.enqueue_installed_icons();
                }
            }
            Message::OpenInstanceModsContent => {
                self.instance_detail_tab = InstanceDetailTab::Content;
                if self.catalog_kind != ContentKind::Mods {
                    self.catalog_kind = ContentKind::Mods;
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                }
                self.instance_content_filter.clear();
                self.refresh_installed_content();
                return self.enqueue_installed_icons();
            }
            Message::OpenInstanceFolder => {
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                match self.instance_manager.game_dir(id) {
                    Ok(game_dir) => {
                        if let Err(err) = std::fs::create_dir_all(&game_dir) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку сборки: {err}"),
                            );
                            return Task::none();
                        }
                        if let Err(err) = open_path_non_blocking(&game_dir) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку в файловом менеджере: {err}"),
                            );
                        }
                    }
                    Err(err) => {
                        self.set_banner(BannerTone::Error, err.to_string());
                    }
                }
            }
            Message::OptimizeSelectedInstance => {
                if self.mods_preset_busy {
                    return Task::none();
                }
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                let hw = match &self.hardware {
                    Some(hw) => hw.clone(),
                    None => {
                        let detected = detect_hardware();
                        self.hardware = Some(detected.clone());
                        detected
                    }
                };
                match apply_optimization_to_instance(&self.instance_manager, &id, &hw) {
                    Ok((updated, plan)) => {
                        let gc_short = if plan
                            .recommended_jvm_args
                            .iter()
                            .any(|a| a == "-XX:+UseZGC")
                        {
                            "ZGC"
                        } else {
                            "G1GC"
                        };
                        let render_dist = plan
                            .graphics_options
                            .iter()
                            .find(|(k, _)| k == "renderDistance")
                            .map(|(_, v)| v.as_str())
                            .unwrap_or("12");

                        let summary_base = format!(
                            "Оптимизировано: {} · RAM {} МБ · {} · прорисовка {} чанков",
                            plan.tier.label(),
                            plan.recommended_ram_mb,
                            gc_short,
                            render_dist
                        );
                        let is_modded_loader = !matches!(updated.loader, ModLoader::Vanilla);
                        self.reload_instances(Some(updated.id.clone()));

                        if is_modded_loader {
                            self.mods_preset_busy = true;
                            self.set_banner(
                                BannerTone::Info,
                                format!("{summary_base} · подбор FPS-модов..."),
                            );
                            return spawn_install_optimization_mods(
                                Arc::clone(&self.http),
                                self.instance_manager.clone(),
                                updated.id,
                                hw,
                                Some(summary_base),
                            );
                        }

                        self.set_banner(
                            BannerTone::Success,
                            format!(
                                "{summary_base}. Для FPS-модов переключитесь на Fabric во вкладке «Каталог»."
                            ),
                        );
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Ошибка автооптимизации: {err}"),
                        );
                    }
                }
            }
            Message::OptimizationModsFinished {
                prefix_summary,
                result,
            } => {
                self.mods_preset_busy = false;
                self.refresh_installed_content();
                match result {
                    Ok(report) => {
                        let mut parts = Vec::new();
                        if !report.installed.is_empty() {
                            parts.push(format!(
                                "установлено {} FPS-модов ({})",
                                report.installed.len(),
                                report.installed.join(", ")
                            ));
                        } else if !report.already_present.is_empty() {
                            parts.push("FPS-моды уже установлены".to_string());
                        } else {
                            parts.push("совместимых FPS-модов для этой версии пока нет".to_string());
                        }
                        if !report.skipped_conflict.is_empty() {
                            parts.push(format!(
                                "пропущено из-за конфликта: {}",
                                report.skipped_conflict.join(", ")
                            ));
                        }
                        let detail = parts.join(" · ");
                        let msg = match prefix_summary {
                            Some(prefix) => format!("{prefix} · {detail}"),
                            None => format!("FPS-моды: {detail}"),
                        };
                        self.set_banner(BannerTone::Success, msg);
                        return self.enqueue_installed_icons();
                    }
                    Err(err) => {
                        let msg = match prefix_summary {
                            Some(prefix) => format!("{prefix} (ошибка установки FPS-модов: {err})"),
                            None => format!("Ошибка установки FPS-модов: {err}"),
                        };
                        self.set_banner(BannerTone::Error, msg);
                    }
                }
            }
            Message::RevertSelectedOptimization => {
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                match revert_optimization_for_instance(&self.instance_manager, &id) {
                    Ok(reverted) => {
                        self.reload_instances(Some(reverted.id));
                        self.set_banner(
                            BannerTone::Success,
                            "Настройки сборки, options.txt и моды оптимизации откачены",
                        );
                    }
                    Err(err) => {
                        self.set_banner(BannerTone::Error, format!("Ошибка отката: {err}"));
                    }
                }
            }

            // ---- Catalog & Mods tab ----
            Message::CatalogInstancePicked(label) => {
                if let Some(found) = self
                    .instances
                    .iter()
                    .find(|i| format!("{} (MC {})", i.name, i.mc_version) == label)
                    .map(|i| i.id.clone())
                {
                    self.selected_instance_id = Some(found.clone());
                    let mut updated_cfg = self.config.clone();
                    updated_cfg.last_selected_instance = Some(found);
                    if updated_cfg.save(&self.paths).is_ok() {
                        self.config = updated_cfg;
                    }
                    self.sync_editor_from_selection();
                    self.restricted_mod_banner = None;
                    self.active_project = None;
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                    let icons_task = self.enqueue_installed_icons();
                    let search_task = self.trigger_catalog_search(false);
                    return Task::batch(vec![icons_task, search_task]);
                }
            }
            Message::CatalogKindSelected(kind) => {
                if self.catalog_kind != kind {
                    self.catalog_kind = kind;
                    if kind != ContentKind::Mods {
                        self.catalog_category = CatalogCategory::All;
                    }
                    self.restricted_mod_banner = None;
                    self.active_project = None;
                    self.available_updates.clear();
                    self.updates_checked_once = false;
                    self.refresh_installed_content();
                    let icons_task = self.enqueue_installed_icons();
                    let search_task = self.trigger_catalog_search(false);
                    return Task::batch(vec![icons_task, search_task]);
                } else if self.active_project.is_some() {
                    self.active_project = None;
                    if self.catalog_hits.is_empty() && !self.catalog_loading {
                        return self.trigger_catalog_search(false);
                    }
                }
            }
            Message::CatalogSourceSelected(source) => {
                if self.catalog_source != source {
                    self.catalog_source = source;
                    return self.trigger_catalog_search(false);
                }
            }
            Message::CatalogSortSelected(sort) => {
                if self.catalog_sort != sort {
                    self.catalog_sort = sort;
                    return self.trigger_catalog_search(false);
                }
            }
            Message::CatalogCategorySelected(cat) => {
                if self.catalog_category != cat {
                    self.catalog_category = cat;
                    return self.trigger_catalog_search(false);
                }
            }
            Message::CatalogQueryChanged(val) => {
                self.catalog_query = val;
            }
            Message::CatalogSearchSubmit => {
                return self.trigger_catalog_search(false);
            }
            Message::CatalogLoadMore => {
                return self.trigger_catalog_search(true);
            }
            Message::CatalogSearchCompleted {
                request_id,
                append,
                result,
            } => {
                if request_id != self.catalog_request_seq {
                    return Task::none();
                }
                self.catalog_loading = false;
                match result {
                    Ok((hits, total_hits)) => {
                        let icon_urls: Vec<String> =
                            hits.iter().filter_map(|h| h.icon_url.clone()).collect();
                        let translate_task = self.enqueue_summary_translations(&hits);
                        if append {
                            let added = hits.len() as u32;
                            for hit in hits {
                                if !self
                                    .catalog_hits
                                    .iter()
                                    .any(|e| e.source == hit.source && e.id == hit.id)
                                {
                                    self.catalog_hits.push(hit);
                                }
                            }
                            self.catalog_offset = self
                                .catalog_offset
                                .saturating_add(added.max(CATALOG_PAGE_SIZE));
                        } else {
                            self.catalog_offset = CATALOG_PAGE_SIZE;
                            self.catalog_hits = hits;
                        }
                        self.catalog_total_hits = total_hits;
                        let icons_task = self.enqueue_images(icon_urls, MAX_ICON_BYTES);
                        return Task::batch(vec![icons_task, translate_task]);
                    }
                    Err(err) => {
                        self.set_banner(BannerTone::Error, format!("Ошибка поиска каталога: {err}"));
                    }
                }
            }
            Message::CatalogInstallHit(hit) => {
                if hit.kind == ContentKind::Modpacks {
                    if self.active_modpack_install.is_some() {
                        self.set_banner(
                            BannerTone::Info,
                            "Уже выполняется установка другого модпака — дождитесь завершения или отмените её.",
                        );
                        return Task::none();
                    }
                    let cancel = LaunchCancelToken::new();
                    self.active_modpack_install = Some(ActiveModpackInstall {
                        title: hit.title.clone(),
                        stage: "Подготовка к установке модпака...".to_string(),
                        current: 0,
                        total: 1,
                        cancel: cancel.clone(),
                    });
                    self.restricted_mod_banner = None;
                    return spawn_install_modpack_from_catalog(
                        Arc::clone(&self.http),
                        self.config.clone(),
                        self.instance_manager.clone(),
                        hit.source,
                        hit.id,
                        None,
                        hit.title,
                        hit.icon_url,
                        hit.website_url,
                        self.modpack_mc_filter.clone(),
                        self.modpack_loader_filter.to_mod_loader(),
                        None,
                        cancel,
                    );
                }

                let key = project_key(hit.source, &hit.id);
                if self.installing_projects.contains_key(&key) {
                    return Task::none();
                }
                let Some(inst) = self.selected_instance().cloned() else {
                    return Task::none();
                };

                let cancel = LaunchCancelToken::new();
                self.installing_projects.insert(
                    key.clone(),
                    ActiveModInstall {
                        key: key.clone(),
                        title: hit.title.clone(),
                        version_id: None,
                        downloaded_bytes: 0,
                        total_bytes: None,
                        started_at: Instant::now(),
                        slow_hint_shown: false,
                        cancel: cancel.clone(),
                    },
                );
                self.restricted_mod_banner = None;

                return spawn_install_catalog_hit(
                    key,
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    inst,
                    hit,
                    cancel,
                );
            }
            Message::CancelModInstall(key) => {
                if let Some(active) = self.installing_projects.get(&key) {
                    active.cancel.cancel();
                }
            }
            Message::ModInstallEvent(ev) => match ev {
                ModInstallEvent::Progress {
                    key,
                    downloaded_bytes,
                    total_bytes,
                } => {
                    if let Some(active) = self.installing_projects.get_mut(&key) {
                        // Reset timer/hint when a new file or dependency download begins
                        if downloaded_bytes < active.downloaded_bytes {
                            active.started_at = Instant::now();
                            active.slow_hint_shown = false;
                        }
                        active.downloaded_bytes = downloaded_bytes;
                        active.total_bytes = total_bytes;
                        let elapsed = active.started_at.elapsed().as_secs_f64();
                        if !active.slow_hint_shown && elapsed >= 5.0 {
                            let speed_bps = downloaded_bytes as f64 / elapsed.max(1.0);
                            if speed_bps < 30.0 * 1024.0 {
                                active.slow_hint_shown = true;
                                self.slow_cdn_hint = true;
                            }
                        }
                    }
                }
                ModInstallEvent::Completed { key, outcome } => {
                    self.installing_projects.remove(&key);
                    self.refresh_installed_content();
                    match outcome {
                        CatalogInstallOutcome::Installed { title, outcome } => {
                            let dep_note = if outcome.installed_dependencies.is_empty() {
                                String::new()
                            } else {
                                format!(" (+{} зав.)", outcome.installed_dependencies.len())
                            };
                            let msg = if outcome.installed_files.is_empty() {
                                format!("«{title}» уже установлен")
                            } else {
                                format!("Установлено: «{title}»{dep_note}")
                            };
                            self.set_banner(BannerTone::Success, msg);
                            return self.enqueue_installed_icons();
                        }
                        CatalogInstallOutcome::Cancelled { title } => {
                            self.set_banner(
                                BannerTone::Info,
                                format!("Установка «{title}» отменена"),
                            );
                        }
                        CatalogInstallOutcome::DistributionRestricted {
                            mod_name,
                            website_url,
                        } => {
                            self.restricted_mod_banner = Some((mod_name.clone(), website_url));
                            self.set_banner(
                                BannerTone::Info,
                                format!(
                                    "«{mod_name}» запрещён для автозагрузки на CurseForge — откройте страницу мода в браузере."
                                ),
                            );
                        }
                        CatalogInstallOutcome::Failed(err) => {
                            self.set_banner(BannerTone::Error, format!("Ошибка установки: {err}"));
                        }
                    }
                }
            },
            Message::DismissSlowCdnHint => {
                self.slow_cdn_hint = false;
            }
            Message::ToggleAutoTranslateRu => {
                let next_val = !self.config.auto_translate_ru;
                let mut updated_cfg = self.config.clone();
                updated_cfg.auto_translate_ru = next_val;
                if updated_cfg.save(&self.paths).is_ok() {
                    self.config = updated_cfg;
                } else {
                    self.config.auto_translate_ru = next_val;
                }

                let mut tasks = Vec::new();
                if next_val {
                    tasks.push(self.enqueue_summary_translations(&self.catalog_hits));
                }
                if let Some(proj) = &mut self.active_project {
                    proj.show_translated_body = next_val;
                    if next_val
                        && proj.body_markdown_ru.is_none()
                        && !proj.translating_body
                        && let Some(details) = &proj.details
                    {
                        let raw_md = if details.body_markdown.trim().is_empty() {
                            details.summary.clone()
                        } else {
                            details.body_markdown.clone()
                        };
                        if !is_predominantly_cyrillic(&raw_md) {
                            proj.translating_body = true;
                            tasks.push(spawn_translate_project_body(
                                proj.request_id,
                                Arc::clone(&self.http),
                                self.paths.clone(),
                                raw_md,
                            ));
                        }
                    }
                }
                return Task::batch(tasks);
            }
            Message::CatalogSummaryTranslated { key, translated } => {
                self.translated_summaries.insert(key, translated);
            }
            Message::ImageLoaded { url, bytes } => {
                self.image_loading.remove(&url);
                match bytes.and_then(CachedImage::from_bytes) {
                    Some(handle) => {
                        self.image_retry_counts.remove(&url);
                        self.image_cache.insert(url, handle);
                    }
                    None => {
                        let count = self.image_retry_counts.entry(url).or_insert(0);
                        *count = count.saturating_add(1);
                    }
                }
            }

            // ---- Full Project Details Page ----
            Message::OpenProjectDetails(hit) => {
                return self.open_project_page(
                    hit.source,
                    hit.kind,
                    hit.id,
                    hit.slug,
                    hit.title,
                    hit.author,
                    hit.icon_url,
                    hit.website_url,
                );
            }
            Message::OpenProjectById {
                source,
                project_id,
                title,
            } => {
                self.active_tab = Tab::Mods;
                return self.open_project_page(
                    source,
                    self.catalog_kind,
                    project_id,
                    String::new(),
                    title,
                    String::new(),
                    None,
                    String::new(),
                );
            }
            Message::CloseProjectDetails => {
                self.active_project = None;
            }
            Message::ProjectDetailsLoaded { request_id, result } => {
                let mut urls_to_load = Vec::new();
                let mut gallery_url_to_load = None;
                let mut translate_md: Option<String> = None;
                let mut translate_summary_item: Option<(String, String)> = None;

                if let Some(proj) = &mut self.active_project
                    && proj.request_id == request_id
                {
                    proj.loading_details = false;
                    match result {
                        Ok(details) => {
                            let md_source = if details.body_markdown.trim().is_empty() {
                                details.summary.as_str()
                            } else {
                                details.body_markdown.as_str()
                            };
                            proj.body_markdown_original = markdown::parse(md_source).collect();
                            proj.body_markdown_ru = None;

                            if proj.show_translated_body && !is_predominantly_cyrillic(md_source) {
                                proj.translating_body = true;
                                translate_md = Some(md_source.to_string());
                            }

                            if self.config.auto_translate_ru
                                && !details.summary.trim().is_empty()
                                && !is_predominantly_cyrillic(&details.summary)
                            {
                                let pkey = project_key(proj.source, &proj.id);
                                if !self.translated_summaries.contains_key(&pkey) {
                                    translate_summary_item = Some((pkey, details.summary.clone()));
                                }
                            }

                            if !details.title.is_empty() {
                                proj.title = details.title.clone();
                            }
                            if !details.slug.is_empty() {
                                proj.slug = details.slug.clone();
                            }
                            if !details.links.website_url.is_empty() {
                                proj.website_url_hint = details.links.website_url.clone();
                            }
                            if let Some(icon) = details.icon_url.clone() {
                                proj.icon_url = Some(icon.clone());
                                urls_to_load.push(icon);
                            }
                            if proj.active_subtab == ProjectSubTab::Gallery
                                && let Some(img) = details.gallery.get(proj.gallery_index)
                            {
                                gallery_url_to_load =
                                    Some(gallery_display_url(details.source, img).to_string());
                            }
                            proj.details = Some(details);
                            proj.details_error = None;
                        }
                        Err(err) => {
                            proj.details_error = Some(err);
                        }
                    }
                }

                let mut tasks = Vec::new();
                if !urls_to_load.is_empty() {
                    tasks.push(self.enqueue_images(urls_to_load, MAX_ICON_BYTES));
                }
                if let Some(g_url) = gallery_url_to_load {
                    tasks.push(self.enqueue_images(vec![g_url], MAX_GALLERY_IMAGE_BYTES));
                }
                if let Some(raw_md) = translate_md {
                    tasks.push(spawn_translate_project_body(
                        request_id,
                        Arc::clone(&self.http),
                        self.paths.clone(),
                        raw_md,
                    ));
                }
                if let Some(item) = translate_summary_item {
                    tasks.push(spawn_translate_summaries(
                        Arc::clone(&self.http),
                        self.paths.clone(),
                        vec![item],
                    ));
                }
                return Task::batch(tasks);
            }
            Message::ProjectBodyTranslated {
                request_id,
                translated_md,
            } => {
                if let Some(proj) = &mut self.active_project
                    && proj.request_id == request_id
                {
                    proj.translating_body = false;
                    if !translated_md.trim().is_empty() {
                        proj.body_markdown_ru = Some(markdown::parse(&translated_md).collect());
                    }
                }
            }
            Message::ToggleProjectTranslation => {
                let mut translate_req: Option<(u64, String)> = None;
                if let Some(proj) = &mut self.active_project {
                    proj.show_translated_body = !proj.show_translated_body;
                    if proj.show_translated_body
                        && proj.body_markdown_ru.is_none()
                        && !proj.translating_body
                        && let Some(details) = &proj.details
                    {
                        let raw_md = if details.body_markdown.trim().is_empty() {
                            details.summary.clone()
                        } else {
                            details.body_markdown.clone()
                        };
                        if !is_predominantly_cyrillic(&raw_md) {
                            proj.translating_body = true;
                            translate_req = Some((proj.request_id, raw_md));
                        }
                    }
                }
                if let Some((request_id, raw_md)) = translate_req {
                    return spawn_translate_project_body(
                        request_id,
                        Arc::clone(&self.http),
                        self.paths.clone(),
                        raw_md,
                    );
                }
            }
            Message::ProjectVersionsLoaded { request_id, result } => {
                if let Some(proj) = &mut self.active_project
                    && proj.request_id == request_id
                {
                    proj.loading_versions = false;
                    match result {
                        Ok(versions) => {
                            proj.versions = versions;
                            proj.versions_error = None;
                        }
                        Err(err) => {
                            proj.versions_error = Some(err);
                        }
                    }
                }
            }
            Message::ToggleProjectAllVersions(include_all) => {
                let is_modpack = self
                    .active_project
                    .as_ref()
                    .is_some_and(|p| p.kind == ContentKind::Modpacks);
                let (mc_version, loader) = if is_modpack {
                    (
                        self.modpack_mc_filter.clone(),
                        self.modpack_loader_filter.to_mod_loader(),
                    )
                } else {
                    let Some(inst) = self.selected_instance().cloned() else {
                        return Task::none();
                    };
                    (inst.mc_version, inst.loader)
                };
                if let Some(proj) = &mut self.active_project {
                    proj.include_all_mc_versions = include_all;
                    proj.loading_versions = true;
                    proj.versions_error = None;
                    return spawn_fetch_project_versions(
                        proj.request_id,
                        Arc::clone(&self.http),
                        self.config.clone(),
                        proj.source,
                        proj.id.clone(),
                        mc_version,
                        loader,
                        proj.kind,
                        include_all,
                    );
                }
            }
            Message::ProjectSubTabSelected(subtab) => {
                let mut gallery_url = None;
                if let Some(proj) = &mut self.active_project {
                    proj.active_subtab = subtab;
                    if subtab == ProjectSubTab::Gallery
                        && let Some(details) = &proj.details
                        && let Some(img) = details.gallery.get(proj.gallery_index)
                    {
                        gallery_url = Some(gallery_display_url(details.source, img).to_string());
                    }
                }
                if let Some(url) = gallery_url {
                    return self.enqueue_images(vec![url], MAX_GALLERY_IMAGE_BYTES);
                }
            }
            Message::VersionChannelSelected(filter) => {
                if let Some(proj) = &mut self.active_project {
                    proj.channel_filter = filter;
                }
            }
            Message::ToggleVersionChangelog(ver) => {
                let mut fetch_cf: Option<(u64, u64, u64, String)> = None;
                if let Some(proj) = &mut self.active_project {
                    if proj.expanded_changelogs.remove(&ver.version_id).is_some() {
                        return Task::none();
                    }
                    if let Some(md) = &ver.changelog_markdown {
                        let text_md = if md.trim().is_empty() {
                            "_Описание изменений не указано._"
                        } else {
                            md.as_str()
                        };
                        proj.expanded_changelogs
                            .insert(ver.version_id.clone(), markdown::parse(text_md).collect());
                    } else if ver.source == ModSource::CurseForge {
                        if let (Ok(mod_id), Ok(file_id)) =
                            (ver.project_id.parse::<u64>(), ver.version_id.parse::<u64>())
                        {
                            proj.loading_changelog_id = Some(ver.version_id.clone());
                            fetch_cf = Some((proj.request_id, mod_id, file_id, ver.version_id));
                        } else {
                            proj.expanded_changelogs.insert(
                                ver.version_id.clone(),
                                markdown::parse("_Описание изменений недоступно._").collect(),
                            );
                        }
                    } else {
                        proj.expanded_changelogs.insert(
                            ver.version_id.clone(),
                            markdown::parse("_Описание изменений не указано._").collect(),
                        );
                    }
                }

                if let Some((request_id, mod_id, file_id, version_id)) = fetch_cf {
                    return spawn_fetch_cf_changelog(
                        request_id,
                        Arc::clone(&self.http),
                        self.config.clone(),
                        mod_id,
                        file_id,
                        version_id,
                    );
                }
            }
            Message::ChangelogLoaded {
                request_id,
                version_id,
                result,
            } => {
                if let Some(proj) = &mut self.active_project
                    && proj.request_id == request_id
                {
                    if proj.loading_changelog_id.as_deref() == Some(version_id.as_str()) {
                        proj.loading_changelog_id = None;
                    }
                    let md_text = match result {
                        Ok(md) if !md.trim().is_empty() => md,
                        Ok(_) => "_Описание изменений не указано._".to_string(),
                        Err(err) => format!("_Не удалось загрузить changelog: {err}_"),
                    };
                    proj.expanded_changelogs
                        .insert(version_id, markdown::parse(&md_text).collect());
                }
            }
            Message::InstallSpecificVersion(ver) => {
                let (title, slug, icon_url, website_url, kind) = match &self.active_project {
                    Some(proj) if proj.id == ver.project_id && proj.source == ver.source => (
                        proj.title.clone(),
                        proj.slug.clone(),
                        proj.icon_url.clone(),
                        proj.website_url_hint.clone(),
                        proj.kind,
                    ),
                    _ => (
                        ver.name.clone(),
                        String::new(),
                        None,
                        String::new(),
                        self.catalog_kind,
                    ),
                };

                if kind == ContentKind::Modpacks {
                    if self.active_modpack_install.is_some() {
                        self.set_banner(
                            BannerTone::Info,
                            "Уже выполняется установка другого модпака — дождитесь завершения или отмените её.",
                        );
                        return Task::none();
                    }
                    let cancel = LaunchCancelToken::new();
                    self.active_modpack_install = Some(ActiveModpackInstall {
                        title: title.clone(),
                        stage: "Подготовка к установке модпака...".to_string(),
                        current: 0,
                        total: 1,
                        cancel: cancel.clone(),
                    });
                    self.restricted_mod_banner = None;
                    return spawn_install_modpack_from_catalog(
                        Arc::clone(&self.http),
                        self.config.clone(),
                        self.instance_manager.clone(),
                        ver.source,
                        ver.project_id,
                        Some(ver.version_id),
                        title,
                        icon_url,
                        website_url,
                        self.modpack_mc_filter.clone(),
                        self.modpack_loader_filter.to_mod_loader(),
                        None,
                        cancel,
                    );
                }

                let key = project_key(ver.source, &ver.project_id);
                if self.installing_projects.contains_key(&key) {
                    return Task::none();
                }
                let Some(inst) = self.selected_instance().cloned() else {
                    return Task::none();
                };

                let cancel = LaunchCancelToken::new();
                self.installing_projects.insert(
                    key.clone(),
                    ActiveModInstall {
                        key: key.clone(),
                        title: title.clone(),
                        version_id: Some(ver.version_id.clone()),
                        downloaded_bytes: 0,
                        total_bytes: ver.file_size_bytes,
                        started_at: Instant::now(),
                        slow_hint_shown: false,
                        cancel: cancel.clone(),
                    },
                );
                self.restricted_mod_banner = None;

                return spawn_install_specific_version(
                    key,
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    inst,
                    ver,
                    title,
                    slug,
                    icon_url,
                    website_url,
                    None,
                    kind,
                    cancel,
                );
            }
            Message::InstallProjectLatest => {
                let Some(proj) = self.active_project.as_ref() else {
                    return Task::none();
                };
                let key = project_key(proj.source, &proj.id);
                if self.installing_projects.contains_key(&key) {
                    return Task::none();
                }
                let best_ver = proj
                    .versions
                    .iter()
                    .filter(|v| v.compatible_with_instance)
                    .find(|v| v.channel == VersionChannel::Release)
                    .or_else(|| proj.versions.iter().find(|v| v.compatible_with_instance))
                    .cloned();
                if let Some(ver) = best_ver {
                    return self.update(Message::InstallSpecificVersion(ver));
                }
                // Fallback if versions list has not arrived yet
                let fallback_hit = ModSearchHit {
                    source: proj.source,
                    kind: proj.kind,
                    id: proj.id.clone(),
                    slug: proj.slug.clone(),
                    title: proj.title.clone(),
                    description: String::new(),
                    author: proj.author_hint.clone(),
                    downloads: 0,
                    website_url: proj.website_url_hint.clone(),
                    icon_url: proj.icon_url.clone(),
                    categories: Vec::new(),
                    client_side: None,
                    server_side: None,
                };
                return self.update(Message::CatalogInstallHit(fallback_hit));
            }
            Message::GalleryPrev => {
                let mut next_url = None;
                if let Some(proj) = &mut self.active_project
                    && let Some(details) = &proj.details
                    && !details.gallery.is_empty()
                {
                    let len = details.gallery.len();
                    proj.gallery_index = if proj.gallery_index == 0 {
                        len - 1
                    } else {
                        proj.gallery_index - 1
                    };
                    if let Some(img) = details.gallery.get(proj.gallery_index) {
                        next_url = Some(gallery_display_url(details.source, img).to_string());
                    }
                }
                if let Some(url) = next_url {
                    return self.enqueue_images(vec![url], MAX_GALLERY_IMAGE_BYTES);
                }
            }
            Message::GalleryNext => {
                let mut next_url = None;
                if let Some(proj) = &mut self.active_project
                    && let Some(details) = &proj.details
                    && !details.gallery.is_empty()
                {
                    proj.gallery_index = (proj.gallery_index + 1) % details.gallery.len();
                    if let Some(img) = details.gallery.get(proj.gallery_index) {
                        next_url = Some(gallery_display_url(details.source, img).to_string());
                    }
                }
                if let Some(url) = next_url {
                    return self.enqueue_images(vec![url], MAX_GALLERY_IMAGE_BYTES);
                }
            }

            // ---- Batch Updates ----
            Message::CheckUpdates => {
                if self.updates_checking || self.updating_all || self.updating_filename.is_some() {
                    return Task::none();
                }
                let Some(inst) = self.selected_instance().cloned() else {
                    return Task::none();
                };
                self.updates_checking = true;
                return spawn_check_updates(
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    inst,
                    self.catalog_kind,
                );
            }
            Message::UpdatesChecked(result) => {
                self.updates_checking = false;
                self.updates_checked_once = true;
                match result {
                    Ok(candidates) => {
                        self.available_updates.clear();
                        let count = candidates.len();
                        for cand in candidates {
                            self.available_updates
                                .insert(cand.installed_filename.clone(), cand);
                        }
                        if count == 0 {
                            self.set_banner(
                                BannerTone::Success,
                                "Все установленные файлы актуальны!",
                            );
                        } else {
                            self.set_banner(
                                BannerTone::Info,
                                format!("Доступно обновлений: {count}"),
                            );
                        }
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Ошибка проверки обновлений: {err}"),
                        );
                    }
                }
            }
            Message::ApplySingleUpdate(cand) => {
                if self.updating_all || self.updating_filename.is_some() {
                    return Task::none();
                }
                let Some(inst) = self.selected_instance().cloned() else {
                    return Task::none();
                };

                let icon_url = self
                    .installed_content
                    .iter()
                    .find(|e| e.filename == cand.installed_filename)
                    .and_then(|e| e.meta.as_ref()?.icon_url.clone());
                let slug = self
                    .installed_content
                    .iter()
                    .find(|e| e.filename == cand.installed_filename)
                    .and_then(|e| e.meta.as_ref()?.slug.clone())
                    .unwrap_or_default();

                self.updating_filename = Some(cand.installed_filename.clone());
                return spawn_apply_single_update(
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    inst,
                    cand,
                    slug,
                    icon_url,
                    self.catalog_kind,
                );
            }
            Message::SingleUpdateCompleted {
                installed_filename,
                outcome,
            } => {
                self.updating_filename = None;
                self.refresh_installed_content();
                match outcome {
                    CatalogInstallOutcome::Installed { title, outcome } => {
                        self.available_updates.remove(&installed_filename);
                        let dep_note = if outcome.installed_dependencies.is_empty() {
                            String::new()
                        } else {
                            format!(" (+{} зав.)", outcome.installed_dependencies.len())
                        };
                        self.set_banner(
                            BannerTone::Success,
                            format!("Обновлено: «{title}»{dep_note}"),
                        );
                        return self.enqueue_installed_icons();
                    }
                    CatalogInstallOutcome::Cancelled { title } => {
                        self.set_banner(BannerTone::Info, format!("Обновление «{title}» отменено"));
                    }
                    CatalogInstallOutcome::DistributionRestricted {
                        mod_name,
                        website_url,
                    } => {
                        self.restricted_mod_banner = Some((mod_name.clone(), website_url));
                        self.set_banner(
                            BannerTone::Info,
                            format!(
                                "«{mod_name}» запрещён для автообновления на CurseForge — обновите вручную на сайте."
                            ),
                        );
                    }
                    CatalogInstallOutcome::Failed(err) => {
                        self.set_banner(BannerTone::Error, format!("Ошибка обновления: {err}"));
                    }
                }
            }
            Message::ApplyAllUpdates => {
                if self.updating_all
                    || self.updating_filename.is_some()
                    || self.available_updates.is_empty()
                {
                    return Task::none();
                }
                let Some(inst) = self.selected_instance().cloned() else {
                    return Task::none();
                };

                let batch: Vec<(ModUpdateCandidate, String, Option<String>)> = self
                    .available_updates
                    .values()
                    .cloned()
                    .map(|cand| {
                        let meta = self
                            .installed_content
                            .iter()
                            .find(|e| e.filename == cand.installed_filename)
                            .and_then(|e| e.meta.as_ref());
                        let slug = meta.and_then(|m| m.slug.clone()).unwrap_or_default();
                        let icon = meta.and_then(|m| m.icon_url.clone());
                        (cand, slug, icon)
                    })
                    .collect();

                self.updating_all = true;
                self.set_banner(
                    BannerTone::Info,
                    format!("Обновление {} файлов...", batch.len()),
                );
                return spawn_apply_all_updates(
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    inst,
                    batch,
                    self.catalog_kind,
                );
            }
            Message::AllUpdatesCompleted {
                updated_filenames,
                updated_count,
                errors,
            } => {
                self.updating_all = false;
                for fname in &updated_filenames {
                    self.available_updates.remove(fname);
                }
                self.refresh_installed_content();
                if errors.is_empty() {
                    self.set_banner(
                        BannerTone::Success,
                        format!("Обновлено файлов: {updated_count}"),
                    );
                } else {
                    self.set_banner(
                        BannerTone::Error,
                        format!(
                            "Обновлено: {updated_count}, ошибок: {} ({})",
                            errors.len(),
                            errors.first().cloned().unwrap_or_default()
                        ),
                    );
                }
                return self.enqueue_installed_icons();
            }
            Message::DismissRestrictedBanner => {
                self.restricted_mod_banner = None;
            }
            Message::OpenContentFolder => {
                if self.catalog_kind == ContentKind::Modpacks {
                    let folder = self.paths.instances_dir();
                    if let Err(err) = open_path_non_blocking(&folder) {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось открыть папку сборок: {err}"),
                        );
                    }
                    return Task::none();
                }
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                match self.instance_manager.game_dir(id) {
                    Ok(game_dir) => {
                        let folder = game_dir.join(self.catalog_kind.game_subdir());
                        if let Err(err) = std::fs::create_dir_all(&folder) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку: {err}"),
                            );
                            return Task::none();
                        }
                        if let Err(err) = open_path_non_blocking(&folder) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку в файловом менеджере: {err}"),
                            );
                        }
                    }
                    Err(err) => self.set_banner(BannerTone::Error, err.to_string()),
                }
            }
            Message::SwitchSelectedToFabric => {
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                match self.instance_manager.get(&id) {
                    Ok(mut fresh) => {
                        fresh.loader = ModLoader::Fabric {
                            version: String::new(),
                        };
                        match self.instance_manager.update(&fresh) {
                            Ok(()) => {
                                let name = fresh.name.clone();
                                self.reload_instances(Some(id));
                                self.set_banner(
                                    BannerTone::Success,
                                    format!("Сборка «{name}» переведена на Fabric (Авто)"),
                                );
                                return self.trigger_catalog_search(false);
                            }
                            Err(err) => {
                                self.set_banner(
                                    BannerTone::Error,
                                    format!("Не удалось обновить сборку: {err}"),
                                );
                            }
                        }
                    }
                    Err(err) => self.set_banner(BannerTone::Error, err.to_string()),
                }
            }
            Message::ToggleInstalledContent(filename) => {
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                match toggle_content(&self.instance_manager, id, self.catalog_kind, &filename) {
                    Ok(updated) => {
                        if let Some(mut cand) = self.available_updates.remove(&filename) {
                            cand.installed_filename = updated.filename.clone();
                            self.available_updates
                                .insert(updated.filename.clone(), cand);
                        }
                        let state = if updated.enabled { "включён" } else { "выключен" };
                        self.refresh_installed_content();
                        self.set_banner(
                            BannerTone::Info,
                            format!("Файл «{}» {state}", updated.filename),
                        );
                    }
                    Err(err) => self.set_banner(BannerTone::Error, err.to_string()),
                }
            }
            Message::RemoveInstalledContent(filename) => {
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                match remove_content(&self.instance_manager, id, self.catalog_kind, &filename) {
                    Ok(()) => {
                        self.available_updates.remove(&filename);
                        self.refresh_installed_content();
                        self.set_banner(
                            BannerTone::Success,
                            format!("Удалено: «{filename}»"),
                        );
                    }
                    Err(err) => self.set_banner(BannerTone::Error, err.to_string()),
                }
            }
            Message::InstallSkinsModPreset => {
                if self.mods_preset_busy {
                    return Task::none();
                }
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                self.mods_preset_busy = true;
                self.set_banner(
                    BannerTone::Info,
                    "Установка CustomSkinLoader с настройкой под Ely.by...",
                );
                let http = Arc::clone(&self.http);
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        install_skins_mod_preset(&http, &mgr, &id)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::SkinsPresetFinished,
                );
            }
            Message::SkinsPresetFinished(result) => {
                self.mods_preset_busy = false;
                self.refresh_installed_content();
                match result {
                    Ok(outcome) => {
                        let msg = if outcome.installed_files.is_empty() {
                            "CustomSkinLoader уже установлен (конфиг Ely.by проверен)".to_string()
                        } else {
                            "CustomSkinLoader установлен и настроен на приоритет скинов Ely.by!"
                                .to_string()
                        };
                        self.set_banner(BannerTone::Success, msg);
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось установить CustomSkinLoader: {err}"),
                        );
                    }
                }
            }

            // ---- Launch pipeline ----
            Message::LaunchSelectedInstance => {
                if self.is_launch_active() {
                    return Task::none();
                }

                let Some(instance) = self.selected_instance().cloned() else {
                    self.set_banner(BannerTone::Error, "Сборка не выбрана");
                    return Task::none();
                };

                let Some(account) = self.active_account().cloned() else {
                    self.set_banner(
                        BannerTone::Error,
                        "Не выбран активный аккаунт. Добавьте офлайн-аккаунт или войдите через Ely.by во вкладке «Аккаунты».",
                    );
                    return Task::none();
                };

                let cancel_token = LaunchCancelToken::new();
                self.launch_cancel = Some(cancel_token.clone());
                self.active_launch_instance_id = Some(instance.id.clone());
                self.active_launch_instance_name = instance.name.clone();
                self.process_state = ProcessState::Preparing {
                    instance_name: instance.name.clone(),
                    stage: "Инициализация запуска...".to_string(),
                    current: 0,
                    total: 1,
                };
                self.banner = None;
                self.push_log(
                    false,
                    format!(
                        "[Koster] Запуск сборки «{}» (MC {}, {}, аккаунт: {})",
                        instance.name, instance.mc_version, instance.loader, account.username
                    ),
                );

                let request = LaunchRequest {
                    paths: self.paths.clone(),
                    config: self.config.clone(),
                    instance,
                    account,
                    hardware: self.hardware.clone(),
                };

                let stream = iced::stream::channel(256, async move |mut output| {
                    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
                    let worker = tokio::spawn(run_launch_pipeline(request, cancel_token, tx));

                    while let Some(event) = rx.recv().await {
                        if output.send(event).await.is_err() {
                            break;
                        }
                    }

                    let _ = worker.await;
                });

                return Task::run(stream, Message::LaunchEvent);
            }
            Message::StopActiveLaunch => {
                if let Some(token) = &self.launch_cancel {
                    token.cancel();
                    self.set_banner(BannerTone::Info, "Остановка процесса...");
                }
            }
            Message::LaunchEvent(event) => match event {
                LaunchEvent::Stage {
                    label,
                    current,
                    total,
                } => {
                    self.process_state = ProcessState::Preparing {
                        instance_name: self.active_launch_instance_name.clone(),
                        stage: label,
                        current,
                        total,
                    };
                }
                LaunchEvent::GameStarted { pid } => {
                    let name = self.active_launch_instance_name.clone();
                    self.process_state = ProcessState::Running {
                        instance_name: name.clone(),
                        pid,
                    };
                    self.push_log(
                        false,
                        format!("[Koster] Процесс Minecraft запущен (PID {pid})."),
                    );
                    self.set_banner(
                        BannerTone::Success,
                        format!("Minecraft «{name}» запущен (PID {pid})"),
                    );
                }
                LaunchEvent::LogLine { is_stderr, line } => {
                    self.push_log(is_stderr, line);
                }
                LaunchEvent::GameExited { exit_code } => {
                    self.launch_cancel = None;
                    self.active_launch_instance_id = None;
                    let name = self.active_launch_instance_name.clone();
                    self.process_state = ProcessState::Exited {
                        instance_name: name.clone(),
                        exit_code,
                    };
                    let summary = match exit_code {
                        Some(0) => format!("Игра «{name}» завершилась штатно (код 0)"),
                        Some(code) => format!("Игра «{name}» завершилась с кодом {code}"),
                        None => format!("Запуск «{name}» остановлен"),
                    };
                    self.push_log(false, format!("[Koster] {summary}."));
                    let tone = match exit_code {
                        Some(0) | None => BannerTone::Info,
                        Some(_) => BannerTone::Error,
                    };
                    self.set_banner(tone, summary);

                    if let Ok(reloaded_accounts) = AccountStore::load(&self.paths) {
                        self.accounts = reloaded_accounts;
                    }
                }
                LaunchEvent::Failed { error } => {
                    self.launch_cancel = None;
                    self.active_launch_instance_id = None;
                    self.process_state = ProcessState::Failed {
                        error: error.clone(),
                    };
                    self.push_log(true, format!("[Koster] Ошибка запуска: {error}"));
                    self.set_banner(BannerTone::Error, format!("Ошибка запуска: {error}"));
                }
            },

            // ---- Create modal ----
            Message::OpenCreateModal => {
                self.create_form = CreateInstanceForm::default();
                if let Some(latest) = self.mc_releases.first() {
                    self.create_form.mc_version = latest.clone();
                }
                self.show_create_modal = true;
                if self.mc_releases.is_empty() && !self.mc_versions_loading {
                    self.mc_versions_loading = true;
                    return spawn_fetch_mc_versions(Arc::clone(&self.http), &self.paths);
                }
            }
            Message::CloseCreateModal => {
                self.show_create_modal = false;
            }
            Message::CreateNameChanged(val) => {
                self.create_form.name = val;
                self.create_form.error = None;
            }
            Message::CreateMcVersionPicked(val) => {
                self.create_form.mc_version = val.clone();
                self.create_form.loader_version.clear();
                self.create_form.error = None;
                if self.create_form.loader != LoaderChoice::Vanilla {
                    let loader = self.create_form.loader;
                    return self.maybe_fetch_loader_versions(loader, &val, false);
                }
            }
            Message::CreateShowSnapshotsToggled(show) => {
                self.create_form.show_snapshots = show;
            }
            Message::CreateLoaderSelected(loader) => {
                self.create_form.loader = loader;
                self.create_form.loader_version.clear();
                self.create_form.error = None;
                if loader != LoaderChoice::Vanilla {
                    let ver = self.create_form.mc_version.clone();
                    return self.maybe_fetch_loader_versions(loader, &ver, false);
                }
            }
            Message::CreateLoaderVersionPicked(val) => {
                self.create_form.loader_version = if val == LOADER_AUTO_OPTION {
                    String::new()
                } else {
                    val
                };
                self.create_form.error = None;
            }
            Message::CreateMemoryChanged(val) => {
                self.create_form.memory_input = val;
                self.create_form.error = None;
            }
            Message::SubmitCreateInstance => {
                let explicit_memory = match opt_trimmed(&self.create_form.memory_input) {
                    None => None,
                    Some(raw) => match raw.parse::<u32>() {
                        Ok(mb) if (512..=65536).contains(&mb) => Some(mb),
                        _ => {
                            self.create_form.error = Some(
                                "RAM должна быть числом от 512 до 65536 МБ (или пустой)".to_string(),
                            );
                            return Task::none();
                        }
                    },
                };

                let loader = self
                    .create_form
                    .loader
                    .to_loader(&self.create_form.loader_version);

                match self.instance_manager.create(
                    &self.create_form.name,
                    &self.create_form.mc_version,
                    loader,
                    explicit_memory,
                ) {
                    Ok(created) => {
                        info!(id = %created.id, "Created new instance");
                        self.show_create_modal = false;
                        let name = created.name.clone();
                        let created_id = created.id.clone();

                        let mut banner_text = format!("Сборка «{name}» создана");
                        if self.config.auto_optimize_new_instances
                            && let Some(hw) = self.hardware.clone()
                            && let Ok((mut optimized, plan)) =
                                apply_optimization_to_instance(&self.instance_manager, &created_id, &hw)
                        {
                            if let Some(user_ram) = explicit_memory {
                                optimized.memory_mb = Some(user_ram);
                                let _ = self.instance_manager.update(&optimized);
                            }
                            banner_text = format!(
                                "Сборка «{name}» создана и оптимизирована под ПК ({} · {} МБ)",
                                plan.tier.label(),
                                optimized.memory_mb.unwrap_or(plan.recommended_ram_mb)
                            );
                        }

                        self.reload_instances(Some(created_id));
                        self.instance_view_mode = InstanceViewMode::Detail;
                        self.instance_detail_tab = InstanceDetailTab::Content;
                        self.set_banner(BannerTone::Success, banner_text);
                        if let Some(ed) = self.editor.as_ref()
                            && ed.loader != LoaderChoice::Vanilla
                        {
                            let loader_choice = ed.loader;
                            let mc_ver = ed.mc_version.clone();
                            return self.maybe_fetch_loader_versions(loader_choice, &mc_ver, false);
                        }
                    }
                    Err(err) => {
                        self.create_form.error = Some(err.to_string());
                    }
                }
            }

            // ---- Instance Editor ----
            Message::EditNameChanged(val) => {
                if let Some(ed) = &mut self.editor {
                    ed.name = val;
                }
            }
            Message::EditMcVersionPicked(val) => {
                let loader_opt = if let Some(ed) = &mut self.editor {
                    ed.mc_version = val.clone();
                    ed.loader_version.clear();
                    Some(ed.loader)
                } else {
                    None
                };
                if let Some(loader) = loader_opt
                    && loader != LoaderChoice::Vanilla
                {
                    return self.maybe_fetch_loader_versions(loader, &val, false);
                }
            }
            Message::EditShowSnapshotsToggled(show) => {
                if let Some(ed) = &mut self.editor {
                    ed.show_snapshots = show;
                }
            }
            Message::EditLoaderSelected(loader) => {
                let mc_ver = if let Some(ed) = &mut self.editor {
                    ed.loader = loader;
                    ed.loader_version.clear();
                    Some(ed.mc_version.clone())
                } else {
                    None
                };
                if loader != LoaderChoice::Vanilla
                    && let Some(ver) = mc_ver
                {
                    return self.maybe_fetch_loader_versions(loader, &ver, false);
                }
            }
            Message::EditLoaderVersionPicked(val) => {
                if let Some(ed) = &mut self.editor {
                    ed.loader_version = if val == LOADER_AUTO_OPTION {
                        String::new()
                    } else {
                        val
                    };
                }
            }
            Message::EditCustomMemoryToggled(enabled) => {
                if let Some(ed) = &mut self.editor {
                    ed.use_custom_memory = enabled;
                    if !enabled {
                        ed.memory_mb = self.config.default_memory_mb;
                        ed.memory_input = ed.memory_mb.to_string();
                    }
                }
            }
            Message::EditMemorySliderChanged(mb) => {
                if let Some(ed) = &mut self.editor {
                    ed.use_custom_memory = true;
                    ed.memory_mb = mb;
                    ed.memory_input = mb.to_string();
                }
            }
            Message::EditMemoryInputChanged(raw) => {
                if let Some(ed) = &mut self.editor {
                    ed.use_custom_memory = true;
                    ed.memory_input = raw.clone();
                    if let Ok(parsed) = raw.trim().parse::<u32>() {
                        ed.memory_mb = parsed.clamp(512, 32768);
                    }
                }
            }
            Message::EditJvmArgsChanged(val) => {
                if let Some(ed) = &mut self.editor {
                    ed.jvm_args_input = val;
                }
            }
            Message::EditJavaPathChanged(val) => {
                if let Some(ed) = &mut self.editor {
                    ed.java_path_input = val;
                }
            }
            Message::EditPreferDiscreteGpuToggled(val) => {
                if let Some(ed) = &mut self.editor {
                    ed.prefer_discrete_gpu = val;
                }
            }
            Message::SaveInstanceEdits => {
                let Some(ed) = self.editor.clone() else {
                    return Task::none();
                };

                let mut existing = match self.instance_manager.get(&ed.instance_id) {
                    Ok(fresh) => fresh,
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось прочитать сборку с диска: {err}"),
                        );
                        return Task::none();
                    }
                };

                let custom_memory = if ed.use_custom_memory {
                    match ed.memory_input.trim().parse::<u32>() {
                        Ok(mb) if (512..=65536).contains(&mb) => Some(mb),
                        _ => {
                            self.set_banner(
                                BannerTone::Error,
                                "RAM сборки должна быть числом от 512 до 65536 МБ",
                            );
                            return Task::none();
                        }
                    }
                } else {
                    None
                };

                existing.name = ed.name.trim().to_string();
                existing.mc_version = ed.mc_version.trim().to_string();
                existing.loader = ed.loader.to_loader(&ed.loader_version);
                existing.memory_mb = custom_memory;
                existing.jvm_args = ed
                    .jvm_args_input
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                existing.java_path = opt_trimmed(&ed.java_path_input).map(PathBuf::from);
                existing.prefer_discrete_gpu = ed.prefer_discrete_gpu;

                match self.instance_manager.update(&existing) {
                    Ok(()) => {
                        info!(id = %existing.id, "Updated instance config");
                        let name = existing.name.clone();
                        self.reload_instances(Some(existing.id));
                        self.set_banner(
                            BannerTone::Success,
                            format!("Изменения сборки «{name}» сохранены"),
                        );
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Ошибка сохранения сборки: {err}"),
                        );
                    }
                }
            }

            // ---- Duplicate & Delete ----
            Message::OpenDuplicatePanel => {
                if let Some(inst) = self.selected_instance() {
                    self.duplicate_name_input = format!("{} Копия", inst.name);
                    self.show_duplicate_panel = true;
                    self.confirm_delete_id = None;
                }
            }
            Message::CancelDuplicatePanel => {
                self.show_duplicate_panel = false;
            }
            Message::DuplicateNameChanged(val) => {
                self.duplicate_name_input = val;
            }
            Message::ConfirmDuplicateInstance => {
                let Some(src_id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                match self
                    .instance_manager
                    .duplicate(&src_id, &self.duplicate_name_input)
                {
                    Ok(copy) => {
                        info!(src = %src_id, dst = %copy.id, "Duplicated instance");
                        self.show_duplicate_panel = false;
                        let copy_name = copy.name.clone();
                        self.reload_instances(Some(copy.id));
                        self.instance_view_mode = InstanceViewMode::Detail;
                        self.instance_detail_tab = InstanceDetailTab::Content;
                        self.set_banner(
                            BannerTone::Success,
                            format!("Создана копия «{copy_name}»"),
                        );
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось дублировать сборку: {err}"),
                        );
                    }
                }
            }
            Message::RequestDeleteInstance(id) => {
                self.show_duplicate_panel = false;
                self.confirm_delete_id = Some(id);
            }
            Message::CancelDeleteInstance => {
                self.confirm_delete_id = None;
            }
            Message::ConfirmDeleteInstance => {
                let Some(id) = self.confirm_delete_id.take() else {
                    return Task::none();
                };
                let deleted_name = self
                    .instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| id.clone());

                match self.instance_manager.delete(&id) {
                    Ok(()) => {
                        info!(id = %id, "Deleted instance");
                        self.instance_view_mode = InstanceViewMode::Grid;
                        self.reload_instances(None);
                        self.set_banner(
                            BannerTone::Success,
                            format!("Сборка «{deleted_name}» удалена"),
                        );
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Ошибка удаления сборки: {err}"),
                        );
                    }
                }
            }

            // ---- Console ----
            Message::ClearConsoleLogs => {
                self.console_logs.clear();
            }
            Message::CopyConsoleLogs => {
                if self.console_logs.is_empty() {
                    self.set_banner(BannerTone::Info, "Консоль пуста — копировать нечего");
                    return Task::none();
                }
                let joined = self
                    .console_logs
                    .iter()
                    .map(|entry| {
                        if entry.is_stderr {
                            format!("[ERR] {}", entry.line)
                        } else {
                            entry.line.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.set_banner(BannerTone::Success, "Лог скопирован в буфер обмена");
                return clipboard::write(joined);
            }

            // ---- Accounts ----
            Message::OfflineUsernameChanged(val) => {
                self.new_offline_username = val;
            }
            Message::AddOfflineAccount => {
                let username = self.new_offline_username.clone();
                let mut updated_accounts = self.accounts.clone();
                match updated_accounts.add_offline(&username) {
                    Ok(added) => {
                        let added_id = added.id;
                        let added_name = added.username.clone();
                        if let Err(err) = updated_accounts.save(&self.paths) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось сохранить аккаунты: {err}"),
                            );
                            return Task::none();
                        }
                        self.accounts = updated_accounts;

                        if self.config.active_account_id.is_none() {
                            let mut updated_cfg = self.config.clone();
                            updated_cfg.active_account_id = Some(added_id);
                            match updated_cfg.save(&self.paths) {
                                Ok(()) => self.config = updated_cfg,
                                Err(err) => {
                                    warn!(error = %err, "Failed to save active_account_id");
                                }
                            }
                        }

                        self.new_offline_username.clear();
                        self.set_banner(
                            BannerTone::Success,
                            format!("Офлайн-аккаунт «{added_name}» добавлен"),
                        );
                    }
                    Err(err) => {
                        self.set_banner(BannerTone::Error, err.to_string());
                    }
                }
            }
            Message::SelectActiveAccount(id) => {
                if let Some(acc) = self.accounts.get(id) {
                    let username = acc.username.clone();
                    let mut updated_cfg = self.config.clone();
                    updated_cfg.active_account_id = Some(id);
                    match updated_cfg.save(&self.paths) {
                        Ok(()) => {
                            self.config = updated_cfg;
                            self.set_banner(
                                BannerTone::Success,
                                format!("Активный аккаунт: {username}"),
                            );
                        }
                        Err(err) => {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Ошибка сохранения активного аккаунта: {err}"),
                            );
                        }
                    }
                }
            }
            Message::DeleteAccount(id) => {
                let mut updated_accounts = self.accounts.clone();
                match updated_accounts.remove(id) {
                    Ok(removed) => {
                        if let Err(err) = updated_accounts.save(&self.paths) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось сохранить аккаунты: {err}"),
                            );
                            return Task::none();
                        }
                        self.accounts = updated_accounts;

                        if self.config.active_account_id == Some(id) {
                            let mut updated_cfg = self.config.clone();
                            updated_cfg.active_account_id =
                                self.accounts.list().first().map(|a| a.id);
                            match updated_cfg.save(&self.paths) {
                                Ok(()) => self.config = updated_cfg,
                                Err(err) => {
                                    warn!(
                                        error = %err,
                                        "Failed to update active_account_id after deletion"
                                    );
                                }
                            }
                        }

                        self.set_banner(
                            BannerTone::Success,
                            format!("Аккаунт «{}» удалён", removed.username),
                        );
                    }
                    Err(err) => {
                        self.set_banner(BannerTone::Error, err.to_string());
                    }
                }
            }
            Message::ElyByUsernameChanged(val) => {
                self.elyby_username = val;
            }
            Message::ElyByPasswordChanged(val) => {
                self.elyby_password = val;
            }
            Message::ElyByTotpChanged(val) => {
                self.elyby_totp = val;
            }
            Message::SubmitElyByLogin => {
                if self.elyby_loading {
                    return Task::none();
                }

                let username = self.elyby_username.trim().to_string();
                let password = std::mem::take(&mut self.elyby_password);
                let totp = opt_trimmed(&self.elyby_totp);

                if username.is_empty() || password.is_empty() {
                    self.set_banner(
                        BannerTone::Error,
                        "Введите логин/Email и пароль для входа в Ely.by",
                    );
                    return Task::none();
                }

                let http = Arc::clone(&self.http);
                let client_token = Uuid::new_v4().to_string();
                self.elyby_loading = true;

                return Task::perform(
                    async move {
                        match elyby::authenticate(
                            &http,
                            &username,
                            &password,
                            totp.as_deref(),
                            &client_token,
                        )
                        .await
                        {
                            Ok(account) => ElyByAuthOutcome::Success(account),
                            Err(KosterError::TwoFactorRequired) => {
                                ElyByAuthOutcome::TwoFactorRequired
                            }
                            Err(err) => ElyByAuthOutcome::Failed(err.to_string()),
                        }
                    },
                    Message::ElyByLoginCompleted,
                );
            }
            Message::ElyByLoginCompleted(outcome) => {
                self.elyby_loading = false;
                match outcome {
                    ElyByAuthOutcome::Success(account) => {
                        let username = account.username.clone();
                        let mut updated_accounts = self.accounts.clone();
                        let account_id = updated_accounts.upsert_elyby(account);

                        if let Err(err) = updated_accounts.save(&self.paths) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось сохранить аккаунт Ely.by: {err}"),
                            );
                            return Task::none();
                        }
                        self.accounts = updated_accounts;

                        if self.config.active_account_id.is_none() {
                            let mut updated_cfg = self.config.clone();
                            updated_cfg.active_account_id = Some(account_id);
                            match updated_cfg.save(&self.paths) {
                                Ok(()) => self.config = updated_cfg,
                                Err(err) => {
                                    warn!(error = %err, "Failed to save active_account_id");
                                }
                            }
                        }

                        self.elyby_username.clear();
                        self.elyby_totp.clear();
                        self.elyby_needs_2fa = false;
                        self.set_banner(
                            BannerTone::Success,
                            format!("Выполнен вход в Ely.by: «{username}»"),
                        );
                    }
                    ElyByAuthOutcome::TwoFactorRequired => {
                        self.elyby_needs_2fa = true;
                        self.set_banner(
                            BannerTone::Info,
                            "Требуется двухфакторная аутентификация (2FA): введите пароль повторно и 6-значный код TOTP.",
                        );
                    }
                    ElyByAuthOutcome::Failed(err) => {
                        self.set_banner(BannerTone::Error, format!("Ошибка входа Ely.by: {err}"));
                    }
                }
            }

            // ---- Settings ----
            Message::SettingsMemorySliderChanged(mb) => {
                self.settings_form.default_memory_mb = mb;
                self.settings_form.default_memory_input = mb.to_string();
            }
            Message::SettingsMemoryInputChanged(raw) => {
                self.settings_form.default_memory_input = raw.clone();
                if let Ok(parsed) = raw.trim().parse::<u32>() {
                    self.settings_form.default_memory_mb = parsed.clamp(512, 32768);
                }
            }
            Message::SettingsAutoPickRam => {
                let hw = match &self.hardware {
                    Some(hw) => hw.clone(),
                    None => {
                        let detected = detect_hardware();
                        self.hardware = Some(detected.clone());
                        detected
                    }
                };
                let recommended = recommend_ram_mb(hw.total_ram_mb, false);
                self.settings_form.default_memory_mb = recommended;
                self.settings_form.default_memory_input = recommended.to_string();
                self.set_banner(
                    BannerTone::Info,
                    format!(
                        "Подобрана оптимальная RAM по умолчанию: {recommended} МБ (нажмите «Сохранить настройки»)"
                    ),
                );
            }
            Message::SettingsAutoOptimizeToggled(enabled) => {
                self.settings_form.auto_optimize_new_instances = enabled;
            }
            Message::SettingsDownloadsChanged(val) => {
                self.settings_form.max_concurrent_downloads = val.clamp(1, 32);
            }
            Message::SettingsProxyModeSelected(mode) => {
                self.settings_form.proxy_mode = mode;
            }
            Message::SettingsProxyUrlChanged(url) => {
                self.settings_form.proxy_url = url;
            }
            Message::SettingsCurseForgeKeyChanged(key) => {
                self.settings_form.curseforge_api_key = key;
            }
            Message::ToggleCurseForgeKeyVisibility => {
                self.settings_form.show_curseforge_key = !self.settings_form.show_curseforge_key;
            }
            Message::SettingsMirrorMojangMetaChanged(v) => {
                self.settings_form.mirror_mojang_meta = v;
            }
            Message::SettingsMirrorMojangAssetsChanged(v) => {
                self.settings_form.mirror_mojang_assets = v;
            }
            Message::SettingsMirrorMojangLibrariesChanged(v) => {
                self.settings_form.mirror_mojang_libraries = v;
            }
            Message::SettingsMirrorModrinthChanged(v) => {
                self.settings_form.mirror_modrinth_api = v;
            }
            Message::SettingsMirrorModrinthCdnChanged(v) => {
                self.settings_form.mirror_modrinth_cdn = v;
            }
            Message::SettingsMirrorCurseForgeChanged(v) => {
                self.settings_form.mirror_curseforge_api = v;
            }
            Message::SettingsMirrorAdoptiumChanged(v) => {
                self.settings_form.mirror_adoptium_api = v;
            }
            Message::ResetSettingsForm => {
                self.settings_form = SettingsForm::from_config(&self.config);
                self.set_banner(BannerTone::Info, "Несохранённые изменения сброшены");
            }
            Message::SaveSettings => {
                let memory_mb = match self.settings_form.default_memory_input.trim().parse::<u32>()
                {
                    Ok(mb) if (512..=65536).contains(&mb) => mb,
                    _ => {
                        self.set_banner(
                            BannerTone::Error,
                            "RAM по умолчанию должна быть числом от 512 до 65536 МБ",
                        );
                        return Task::none();
                    }
                };

                let proxy = match self.settings_form.proxy_mode {
                    ProxyModeChoice::None => ProxyConfig::None,
                    ProxyModeChoice::System => ProxyConfig::System,
                    ProxyModeChoice::Custom => ProxyConfig::Custom {
                        url: self.settings_form.proxy_url.trim().to_string(),
                    },
                };

                let candidate = AppConfig {
                    default_memory_mb: memory_mb,
                    max_concurrent_downloads: self.settings_form.max_concurrent_downloads as usize,
                    proxy,
                    mirrors: MirrorConfig {
                        mojang_meta: opt_trimmed(&self.settings_form.mirror_mojang_meta),
                        mojang_assets: opt_trimmed(&self.settings_form.mirror_mojang_assets),
                        mojang_libraries: opt_trimmed(&self.settings_form.mirror_mojang_libraries),
                        modrinth_api: opt_trimmed(&self.settings_form.mirror_modrinth_api),
                        modrinth_cdn: opt_trimmed(&self.settings_form.mirror_modrinth_cdn),
                        curseforge_api: opt_trimmed(&self.settings_form.mirror_curseforge_api),
                        adoptium_api: opt_trimmed(&self.settings_form.mirror_adoptium_api),
                    },
                    curseforge_api_key: opt_trimmed(&self.settings_form.curseforge_api_key),
                    microsoft_client_id: self.config.microsoft_client_id.clone(),
                    last_selected_instance: self.config.last_selected_instance.clone(),
                    active_account_id: self.config.active_account_id,
                    auto_optimize_new_instances: self.settings_form.auto_optimize_new_instances,
                    auto_translate_ru: self.config.auto_translate_ru,
                    background: self.config.background.clone(),
                };

                match candidate.save(&self.paths) {
                    Ok(()) => {
                        info!("Saved AppConfig; rebuilding shared HttpClient");
                        self.config = candidate;
                        self.http = Arc::new(build_http_client(&self.config));
                        self.image_retry_counts.clear();
                        self.slow_cdn_hint = false;
                        self.settings_form = SettingsForm::from_config(&self.config);
                        self.sync_editor_from_selection();
                        self.set_banner(BannerTone::Success, "Настройки успешно сохранены");
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Ошибка сохранения настроек: {err}"),
                        );
                    }
                }
            }

            // ---- Custom Instance Icons (Sprint 4.7) ----
            Message::PickInstanceIcon => {
                if self.selected_instance_id.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Выберите иконку сборки")
                            .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "gif", "svg"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::InstanceIconPicked,
                );
            }
            Message::InstanceIconPicked(Some(path)) => {
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                match self.instance_manager.set_instance_icon(&id, &path) {
                    Ok(_) => {
                        self.reload_instances(Some(id));
                        self.set_banner(BannerTone::Success, "Иконка сборки обновлена");
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось установить иконку: {err}"),
                        );
                    }
                }
            }
            Message::InstanceIconPicked(None) => {}
            Message::ClearInstanceIcon => {
                let Some(id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                match self.instance_manager.clear_instance_icon(&id) {
                    Ok(_) => {
                        self.reload_instances(Some(id));
                        self.set_banner(BannerTone::Info, "Иконка сборки сброшена");
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось сбросить иконку: {err}"),
                        );
                    }
                }
            }

            // ---- Instance Worlds Tab (Sprint 4.7) ----
            Message::RefreshInstanceWorlds => {
                self.import_state.world_import_busy = false;
                self.refresh_instance_worlds();
            }
            Message::PickWorldZipForSelected => {
                let Some(target_id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Выберите ZIP-архив карты Minecraft")
                            .add_filter("ZIP-архив карты", &["zip"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf());
                        let zip_path = picked?;
                        let id_c = target_id.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            import_world_from_zip(&mgr, &id_c, &zip_path)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        Some((target_id, res))
                    },
                    |opt| match opt {
                        Some((target_instance_id, result)) => Message::WorldImportCompleted {
                            target_instance_id,
                            result,
                        },
                        None => Message::RefreshInstanceWorlds,
                    },
                );
            }
            Message::PickWorldFolderForSelected => {
                let Some(target_id) = self.selected_instance_id.clone() else {
                    return Task::none();
                };
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Выберите папку мира Minecraft (с level.dat)")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf());
                        let folder_path = picked?;
                        let id_c = target_id.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            import_world_from_folder(&mgr, &id_c, &folder_path)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        Some((target_id, res))
                    },
                    |opt| match opt {
                        Some((target_instance_id, result)) => Message::WorldImportCompleted {
                            target_instance_id,
                            result,
                        },
                        None => Message::RefreshInstanceWorlds,
                    },
                );
            }
            Message::WorldImportCompleted {
                target_instance_id,
                result,
            } => {
                self.import_state.world_import_busy = false;
                if self.selected_instance_id.as_deref() == Some(target_instance_id.as_str()) {
                    self.refresh_instance_worlds();
                } else {
                    self.instance_card_meta =
                        compute_all_instance_card_meta(&self.instance_manager, &self.instances);
                }
                match result {
                    Ok(world_name) => {
                        let msg = format!("Мир «{world_name}» успешно импортирован!");
                        self.import_state.error = None;
                        self.import_state.notice = Some(msg.clone());
                        self.set_banner(BannerTone::Success, msg);
                    }
                    Err(err) => {
                        let msg = format!("Ошибка импорта мира: {err}");
                        self.import_state.error = Some(msg.clone());
                        self.set_banner(BannerTone::Error, msg);
                    }
                }
            }
            Message::OpenSavesFolder => {
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                match self.instance_manager.game_dir(id) {
                    Ok(game_dir) => {
                        let saves = game_dir.join("saves");
                        if let Err(err) = std::fs::create_dir_all(&saves) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку saves: {err}"),
                            );
                            return Task::none();
                        }
                        if let Err(err) = open_path_non_blocking(&saves) {
                            self.set_banner(
                                BannerTone::Error,
                                format!("Не удалось открыть папку: {err}"),
                            );
                        }
                    }
                    Err(err) => self.set_banner(BannerTone::Error, err.to_string()),
                }
            }
            Message::OpenWorldFolder(path) => {
                if let Err(err) = open_path_non_blocking(&path) {
                    self.set_banner(
                        BannerTone::Error,
                        format!("Не удалось открыть папку мира: {err}"),
                    );
                }
            }
            Message::RequestDeleteWorld(folder_name) => {
                self.confirm_delete_world = Some(folder_name);
            }
            Message::CancelDeleteWorld => {
                self.confirm_delete_world = None;
            }
            Message::ConfirmDeleteWorld => {
                let Some(id) = self.selected_instance_id.as_deref() else {
                    return Task::none();
                };
                let Some(world_name) = self.confirm_delete_world.take() else {
                    return Task::none();
                };
                match delete_instance_world(&self.instance_manager, id, &world_name) {
                    Ok(()) => {
                        self.refresh_instance_worlds();
                        self.set_banner(BannerTone::Success, format!("Мир «{world_name}» удалён"));
                    }
                    Err(err) => {
                        self.set_banner(
                            BannerTone::Error,
                            format!("Не удалось удалить мир: {err}"),
                        );
                    }
                }
            }

            // ---- Modpacks Storefront & Installer (Sprint 4.7) ----
            Message::ModpackMcFilterPicked(val) => {
                let next = if val == MODPACK_MC_ANY_OPTION {
                    String::new()
                } else {
                    val
                };
                if self.modpack_mc_filter != next {
                    self.modpack_mc_filter = next;
                    return self.trigger_catalog_search(false);
                }
            }
            Message::ModpackLoaderFilterPicked(loader_filter) => {
                if self.modpack_loader_filter != loader_filter {
                    self.modpack_loader_filter = loader_filter;
                    return self.trigger_catalog_search(false);
                }
            }
            Message::CancelModpackInstall => {
                if let Some(active) = &self.active_modpack_install {
                    active.cancel.cancel();
                    self.set_banner(BannerTone::Info, "Отмена установки модпака...");
                }
            }
            Message::ModpackInstallEvent(ev) => match ev {
                ModpackInstallEvent::Stage {
                    label,
                    current,
                    total,
                } => {
                    if let Some(active) = &mut self.active_modpack_install {
                        active.stage = label;
                        active.current = current;
                        active.total = total;
                    }
                }
                ModpackInstallEvent::Finished(outcome) => {
                    let outcome = *outcome;
                    self.active_modpack_install = None;
                    self.show_import_modal = false;
                    let inst_id = outcome.instance.id.clone();
                    let inst_name = outcome.instance.name.clone();
                    self.reload_instances(Some(inst_id.clone()));

                    // Open the newly installed modpack instance immediately
                    self.active_tab = Tab::Instances;
                    self.instance_view_mode = InstanceViewMode::Detail;
                    self.instance_detail_tab = InstanceDetailTab::Content;
                    self.ensure_instance_content_kind();
                    self.refresh_installed_content();
                    self.refresh_instance_worlds();

                    let mut parts = vec![format!("скачано файлов: {}", outcome.downloaded_files)];
                    if outcome.modrinth_fallback_files > 0 {
                        parts.push(format!(
                            "{} из них найдено на Modrinth по SHA-1",
                            outcome.modrinth_fallback_files
                        ));
                    }
                    if outcome.extracted_overrides > 0 {
                        parts.push(format!("overrides: {}", outcome.extracted_overrides));
                    }

                    if outcome.pending_manual.is_empty() {
                        self.set_banner(
                            BannerTone::Success,
                            format!("Модпак «{inst_name}» установлен ({})!", parts.join(" · ")),
                        );
                    } else {
                        let pending_n = outcome.pending_manual.len();
                        self.set_banner(
                            BannerTone::Info,
                            format!(
                                "Модпак «{inst_name}» создан ({}) — требуется докачать вручную: {pending_n}",
                                parts.join(" · ")
                            ),
                        );
                        self.pending_manual_modal = Some(PendingManualModalState {
                            instance_id: inst_id,
                            instance_name: inst_name,
                            items: outcome.pending_manual,
                            picked_up_total: 0,
                            busy: false,
                            status_note: None,
                            status_is_error: false,
                        });
                    }
                    return self.enqueue_installed_icons();
                }
                ModpackInstallEvent::Cancelled => {
                    self.active_modpack_install = None;
                    self.set_banner(BannerTone::Info, "Установка модпака отменена");
                }
                ModpackInstallEvent::Failed(err) => {
                    self.active_modpack_install = None;
                    self.import_state.error = Some(err.clone());
                    self.set_banner(
                        BannerTone::Error,
                        format!("Ошибка установки модпака: {err}"),
                    );
                }
            },

            // ---- Prism-style Manual CurseForge Downloads Modal ----
            Message::CloseManualDownloadsModal => {
                self.pending_manual_modal = None;
                self.refresh_installed_content();
            }
            Message::ManualOpenBatchInBrowser => {
                if let Some(modal) = &mut self.pending_manual_modal {
                    let mut opened = 0_usize;
                    let mut last_err = None;
                    for item in modal.items.iter().take(5) {
                        if let Err(err) = open_target_non_blocking(&item.website_url) {
                            last_err = Some(err.to_string());
                        } else {
                            opened += 1;
                        }
                    }
                    if let Some(err) = last_err {
                        modal.status_note = Some(format!(
                            "Открыто {opened} вкладок (ошибка запуска браузера: {err})"
                        ));
                        modal.status_is_error = true;
                    } else {
                        modal.status_note = Some(format!(
                            "Открыто {opened} страниц на CurseForge. Скачайте файлы в «Загрузки» и нажмите «Подхватить из Загрузок»."
                        ));
                        modal.status_is_error = false;
                    }
                }
            }
            Message::ManualPickupDefaultDownloads => {
                let Some(modal) = &mut self.pending_manual_modal else {
                    return Task::none();
                };
                if modal.busy {
                    return Task::none();
                }
                let dirs = default_download_dirs();
                if dirs.is_empty() {
                    modal.status_note = Some(
                        "Не удалось определить системную папку «Загрузки» — укажите папку вручную."
                            .to_string(),
                    );
                    modal.status_is_error = true;
                    return Task::none();
                }
                modal.busy = true;
                modal.status_note = Some("Сканирование папки «Загрузки»...".to_string());
                modal.status_is_error = false;
                return spawn_manual_pickup(
                    self.instance_manager.clone(),
                    modal.instance_id.clone(),
                    modal.items.clone(),
                    dirs,
                );
            }
            Message::ManualPickupCustomFolder => {
                if self.pending_manual_modal.as_ref().is_none_or(|m| m.busy) {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Выберите папку со скачанными модами")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::ManualPickupCustomFolderPicked,
                );
            }
            Message::ManualPickupCustomFolderPicked(Some(dir)) => {
                let Some(modal) = &mut self.pending_manual_modal else {
                    return Task::none();
                };
                modal.busy = true;
                modal.status_note = Some(format!("Сканирование {}...", dir.display()));
                modal.status_is_error = false;
                return spawn_manual_pickup(
                    self.instance_manager.clone(),
                    modal.instance_id.clone(),
                    modal.items.clone(),
                    vec![dir],
                );
            }
            Message::ManualPickupCustomFolderPicked(None) => {}
            Message::ManualPickupFinished(result) => {
                let mut completed_all = false;
                let mut completed_name = String::new();
                let mut total_picked = 0_usize;

                if let Some(modal) = &mut self.pending_manual_modal {
                    modal.busy = false;
                    match result {
                        Ok(res) => {
                            let newly = res.picked_up.len();
                            modal.picked_up_total += newly;
                            modal.items = res.remaining;
                            if modal.items.is_empty() {
                                completed_all = true;
                                completed_name = modal.instance_name.clone();
                                total_picked = modal.picked_up_total;
                            } else if newly > 0 {
                                modal.status_note = Some(format!(
                                    "Подхвачено файлов: {newly}! Осталось скачать: {}.",
                                    modal.items.len()
                                ));
                                modal.status_is_error = false;
                            } else {
                                modal.status_note = Some(
                                    "Подходящих файлов не найдено. Проверьте, что загрузка завершилась и файлы находятся в выбранной папке."
                                        .to_string(),
                                );
                                modal.status_is_error = false;
                            }
                        }
                        Err(err) => {
                            modal.status_note = Some(format!("Ошибка сканирования: {err}"));
                            modal.status_is_error = true;
                        }
                    }
                }

                if completed_all {
                    self.pending_manual_modal = None;
                    self.set_banner(
                        BannerTone::Success,
                        format!(
                            "Все недостающие файлы ({total_picked}) успешно добавлены в «{completed_name}»!"
                        ),
                    );
                }
                self.refresh_installed_content();
                return self.enqueue_installed_icons();
            }

            // ---- Import Wizard Modal (Sprint 4.7) ----
            Message::OpenImportModal(tab) => {
                self.show_import_modal = true;
                self.import_state.active_tab = tab;
                self.import_state.error = None;
                self.import_state.notice = None;
                if self.import_state.world_target_instance_id.is_none() {
                    self.import_state.world_target_instance_id = self
                        .selected_instance_id
                        .clone()
                        .or_else(|| self.instances.first().map(|i| i.id.clone()));
                }
                if tab == ImportTab::Launchers
                    && !self.import_state.scanned_once
                    && !self.import_state.scanning
                {
                    self.import_state.scanning = true;
                    return spawn_scan_external_launchers();
                }
            }
            Message::CloseImportModal => {
                self.show_import_modal = false;
            }
            Message::SelectImportTab(tab) => {
                self.import_state.active_tab = tab;
                self.import_state.error = None;
                self.import_state.notice = None;
                if tab == ImportTab::Launchers
                    && !self.import_state.scanned_once
                    && !self.import_state.scanning
                {
                    self.import_state.scanning = true;
                    return spawn_scan_external_launchers();
                }
            }
            Message::ScanExternalLaunchers => {
                if !self.import_state.scanning {
                    self.import_state.scanning = true;
                    self.import_state.error = None;
                    return spawn_scan_external_launchers();
                }
            }
            Message::ExternalLaunchersScanned(discovery) => {
                self.import_state.scanning = false;
                self.import_state.scanned_once = true;
                let default_mc = self
                    .mc_releases
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "1.21.4".to_string());
                self.import_state.profiles = discovery
                    .profiles
                    .into_iter()
                    .map(|p| ImportLauncherProfileRow::from_profile(p, &default_mc))
                    .collect();
                self.import_state.discovered_worlds = discovery.worlds;
            }
            Message::PickCustomLauncherFolder => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Выберите папку .minecraft или сборки другого лаунчера")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::CustomLauncherFolderPicked,
                );
            }
            Message::CustomLauncherFolderPicked(Some(path)) => {
                self.import_state.error = None;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || inspect_custom_minecraft_folder(&path))
                            .await
                            .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                            .and_then(|r| r.map(Box::new).map_err(|e| e.to_string()))
                    },
                    Message::CustomLauncherInspected,
                );
            }
            Message::CustomLauncherFolderPicked(None) => {}
            Message::CustomLauncherInspected(result) => match result {
                Ok(profile) => {
                    let profile = *profile;
                    let default_mc = self
                        .mc_releases
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "1.21.4".to_string());
                    if !self
                        .import_state
                        .profiles
                        .iter()
                        .any(|r| r.profile.game_dir == profile.game_dir)
                    {
                        self.import_state
                            .profiles
                            .insert(0, ImportLauncherProfileRow::from_profile(profile, &default_mc));
                    }
                    self.import_state.notice =
                        Some("Папка проанализирована и добавлена в список импорта.".to_string());
                }
                Err(err) => {
                    self.import_state.error = Some(err);
                }
            },
            Message::ImportProfileNameChanged(idx, val) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.custom_name = val;
                }
            }
            Message::ImportProfileMcChanged(idx, val) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.mc_version = val;
                }
            }
            Message::ImportProfileLoaderSelected(idx, loader) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.loader = loader;
                }
            }
            Message::ImportProfileToggleMods(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_mods = v;
                }
            }
            Message::ImportProfileToggleSaves(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_saves = v;
                }
            }
            Message::ImportProfileToggleResourcepacks(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_resourcepacks = v;
                }
            }
            Message::ImportProfileToggleShaderpacks(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_shaderpacks = v;
                }
            }
            Message::ImportProfileToggleConfig(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_config = v;
                }
            }
            Message::ImportProfileToggleOptions(idx, v) => {
                if let Some(row) = self.import_state.profiles.get_mut(idx) {
                    row.copy_options = v;
                }
            }
            Message::SubmitImportProfile(idx) => {
                if self.import_state.importing_profile_idx.is_some() {
                    return Task::none();
                }
                let Some(row) = self.import_state.profiles.get(idx).cloned() else {
                    return Task::none();
                };
                let new_name = row.custom_name.trim().to_string();
                let mc_ver = row.mc_version.trim().to_string();
                if new_name.is_empty() || mc_ver.is_empty() {
                    self.import_state.error =
                        Some("Укажите название сборки и версию Minecraft.".to_string());
                    return Task::none();
                }
                let loader = match &row.profile.loader_hint {
                    Some(hint) if LoaderChoice::from_loader(hint).0 == row.loader => hint.clone(),
                    _ => row.loader.to_loader(""),
                };
                let opts = ImportOptions {
                    copy_saves: row.copy_saves,
                    copy_mods: row.copy_mods,
                    copy_config: row.copy_config,
                    copy_resourcepacks: row.copy_resourcepacks,
                    copy_shaderpacks: row.copy_shaderpacks,
                    copy_options: row.copy_options,
                    copy_servers: row.copy_options,
                };
                self.import_state.importing_profile_idx = Some(idx);
                self.import_state.error = None;
                self.import_state.notice = Some(format!("Копирование «{new_name}»..."));
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let res = tokio::task::spawn_blocking(move || {
                            import_external_profile(&mgr, &row.profile, &new_name, &mc_ver, loader, &opts)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map(Box::new).map_err(|e| e.to_string()));
                        (idx, res)
                    },
                    |(idx, result)| Message::ImportProfileFinished { idx, result },
                );
            }
            Message::ImportProfileFinished { idx, result } => {
                self.import_state.importing_profile_idx = None;
                match result {
                    Ok(created) => {
                        let created = *created;
                        if let Some(row) = self.import_state.profiles.get_mut(idx) {
                            row.imported = true;
                        }
                        if self.import_state.world_target_instance_id.is_none() {
                            self.import_state.world_target_instance_id = Some(created.id.clone());
                        }
                        let msg = format!(
                            "Сборка «{}» (MC {} · {}) успешно импортирована!",
                            created.name, created.mc_version, created.loader
                        );
                        self.reload_instances(Some(created.id));
                        self.import_state.notice = Some(msg.clone());
                        self.set_banner(BannerTone::Success, msg);
                    }
                    Err(err) => {
                        self.import_state.error = Some(format!("Ошибка импорта: {err}"));
                    }
                }
            }
            Message::ImportWorldTargetPicked(label) => {
                if let Some(found) = self
                    .instances
                    .iter()
                    .find(|i| format!("{} (MC {})", i.name, i.mc_version) == label)
                {
                    self.import_state.world_target_instance_id = Some(found.id.clone());
                }
            }
            Message::ImportExternalWorld(world) => {
                if self.import_state.importing_world_key.is_some() {
                    return Task::none();
                }
                let Some(target_id) = self
                    .import_state
                    .world_target_instance_id
                    .clone()
                    .or_else(|| self.selected_instance_id.clone())
                    .or_else(|| self.instances.first().map(|i| i.id.clone()))
                else {
                    self.import_state.error = Some(
                        "Сначала создайте или импортируйте хотя бы одну сборку в Костёр."
                            .to_string(),
                    );
                    return Task::none();
                };
                let key = world.path.to_string_lossy().into_owned();
                let src_path = world.path.clone();
                self.import_state.importing_world_key = Some(key.clone());
                self.import_state.error = None;
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let res = tokio::task::spawn_blocking(move || {
                            import_world_from_folder(&mgr, &target_id, &src_path)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        (key, res)
                    },
                    |(key, result)| Message::ImportExternalWorldFinished { key, result },
                );
            }
            Message::ImportExternalWorldFinished { key, result } => {
                self.import_state.importing_world_key = None;
                self.refresh_instance_worlds();
                self.instance_card_meta =
                    compute_all_instance_card_meta(&self.instance_manager, &self.instances);
                match result {
                    Ok(world_name) => {
                        self.import_state.imported_world_keys.insert(key);
                        let msg = format!("Мир «{world_name}» перенесён!");
                        self.import_state.notice = Some(msg.clone());
                        self.set_banner(BannerTone::Success, msg);
                    }
                    Err(err) => {
                        self.import_state.error = Some(format!("Ошибка переноса мира: {err}"));
                    }
                }
            }
            Message::PickModpackFile => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Выберите файл модпака (.mrpack или CurseForge .zip)")
                            .add_filter("Модпаки Minecraft", &["mrpack", "zip"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Message::ModpackFilePicked,
                );
            }
            Message::ModpackFilePicked(Some(path)) => {
                self.import_state.modpack_file_path = Some(path.clone());
                self.import_state.modpack_preview = None;
                self.import_state.modpack_inspect_error = None;
                self.import_state.error = None;
                return Task::perform(
                    async move {
                        let path_c = path.clone();
                        let res = tokio::task::spawn_blocking(move || inspect_modpack_archive(&path_c))
                            .await
                            .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                            .and_then(|r| r.map(Box::new).map_err(|e| e.to_string()));
                        (path, res)
                    },
                    |(path, result)| Message::ModpackFileInspected { path, result },
                );
            }
            Message::ModpackFilePicked(None) => {}
            Message::ModpackFileInspected { path, result } => {
                if self.import_state.modpack_file_path.as_ref() != Some(&path) {
                    return Task::none();
                }
                match result {
                    Ok(preview) => {
                        let preview = *preview;
                        self.import_state.modpack_custom_name = preview.name.clone();
                        self.import_state.modpack_preview = Some(preview);
                        self.import_state.modpack_inspect_error = None;
                    }
                    Err(err) => {
                        self.import_state.modpack_preview = None;
                        self.import_state.modpack_inspect_error = Some(err);
                    }
                }
            }
            Message::ImportModpackNameChanged(val) => {
                self.import_state.modpack_custom_name = val;
            }
            Message::SubmitImportModpackFile => {
                if self.active_modpack_install.is_some() {
                    self.import_state.error =
                        Some("Уже выполняется установка другого модпака.".to_string());
                    return Task::none();
                }
                let Some(path) = self.import_state.modpack_file_path.clone() else {
                    return Task::none();
                };
                let Some(preview) = self.import_state.modpack_preview.clone() else {
                    return Task::none();
                };
                let custom_name = opt_trimmed(&self.import_state.modpack_custom_name);
                let display_title = custom_name
                    .clone()
                    .unwrap_or_else(|| preview.name.clone());
                let cancel = LaunchCancelToken::new();
                self.active_modpack_install = Some(ActiveModpackInstall {
                    title: display_title,
                    stage: "Запуск установки модпака...".to_string(),
                    current: 0,
                    total: preview.file_count.max(1) as u32,
                    cancel: cancel.clone(),
                });
                self.import_state.error = None;
                return spawn_install_modpack_from_file(
                    Arc::clone(&self.http),
                    self.config.clone(),
                    self.instance_manager.clone(),
                    path,
                    preview.format,
                    custom_name,
                    cancel,
                );
            }
            Message::ImportMapPickZip => {
                let Some(target_id) = self
                    .import_state
                    .world_target_instance_id
                    .clone()
                    .or_else(|| self.selected_instance_id.clone())
                    .or_else(|| self.instances.first().map(|i| i.id.clone()))
                else {
                    self.import_state.error =
                        Some("Сначала создайте сборку, в которую нужно добавить карту.".to_string());
                    return Task::none();
                };
                self.import_state.world_import_busy = true;
                self.import_state.error = None;
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Выберите ZIP-архив карты Minecraft")
                            .add_filter("ZIP-архив карты", &["zip"])
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf());
                        let zip_path = picked?;
                        let id_c = target_id.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            import_world_from_zip(&mgr, &id_c, &zip_path)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        Some((target_id, res))
                    },
                    |opt| match opt {
                        Some((target_instance_id, result)) => Message::WorldImportCompleted {
                            target_instance_id,
                            result,
                        },
                        None => Message::RefreshInstanceWorlds,
                    },
                );
            }
            Message::ImportMapPickFolder => {
                let Some(target_id) = self
                    .import_state
                    .world_target_instance_id
                    .clone()
                    .or_else(|| self.selected_instance_id.clone())
                    .or_else(|| self.instances.first().map(|i| i.id.clone()))
                else {
                    self.import_state.error =
                        Some("Сначала создайте сборку, в которую нужно добавить мир.".to_string());
                    return Task::none();
                };
                self.import_state.world_import_busy = true;
                self.import_state.error = None;
                let mgr = self.instance_manager.clone();
                return Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Выберите папку мира Minecraft (с level.dat)")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf());
                        let folder_path = picked?;
                        let id_c = target_id.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            import_world_from_folder(&mgr, &id_c, &folder_path)
                        })
                        .await
                        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        Some((target_id, res))
                    },
                    |opt| match opt {
                        Some((target_instance_id, result)) => Message::WorldImportCompleted {
                            target_instance_id,
                            result,
                        },
                        None => Message::RefreshInstanceWorlds,
                    },
                );
            }
        }

        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let sidebar = self.view_sidebar();

        let page: Element<'_, Message> = match self.active_tab {
            Tab::Instances => views::instances::view(self),
            Tab::Mods => views::mods::view(self),
            Tab::Console => views::console::view(self),
            Tab::Accounts => views::accounts::view(self),
            Tab::Settings => views::settings::view(self),
        };

        let mut main_col = column![].spacing(14).width(Length::Fill).height(Length::Fill);

        if let Some(banner) = &self.banner {
            main_col = main_col.push(
                container(
                    row![
                        text(&banner.message)
                            .size(13)
                            .color(theme::TEXT_PRIMARY)
                            .width(Length::Fill),
                        button(icons::icon(icons::CLOSE, 14.0, theme::TEXT_SECONDARY))
                            .padding([4, 6])
                            .style(theme::ghost_button)
                            .on_press(Message::DismissBanner),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .padding([10, 14])
                .width(Length::Fill)
                .style(theme::banner_container(banner.tone)),
            );
        }

        main_col = main_col.push(container(page).width(Length::Fill).height(Length::Fill));

        let root_layout = row![
            sidebar,
            container(main_col)
                .padding(Padding {
                    top: 20.0,
                    right: 24.0,
                    bottom: 20.0,
                    left: 24.0,
                })
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        if self.pending_manual_modal.is_some() {
            stack![root_layout, views::import::view_manual_downloads_modal(self)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else if self.show_import_modal {
            stack![root_layout, views::import::view_import_modal(self)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else if self.show_create_modal {
            stack![root_layout, views::instances::view_create_modal(self)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            root_layout.into()
        }
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let campfire_badge = container(icons::logo_campfire(28.0))
            .width(Length::Fixed(38.0))
            .height(Length::Fixed(38.0))
            .center_x(Length::Fixed(38.0))
            .center_y(Length::Fixed(38.0))
            .style(theme::campfire_badge);

        let brand = row![
            campfire_badge,
            column![
                text("Костёр")
                    .font(theme::FONT_BOLD)
                    .size(20)
                    .color(theme::TEXT_PRIMARY),
                text("v0.1.0")
                    .font(theme::FONT_MEDIUM)
                    .size(11)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        type NavBadge = (String, fn(&Theme) -> container::Style);

        let nav_item = |label: &'static str,
                        svg_bytes: &'static [u8],
                        badge: Option<NavBadge>,
                        tab: Tab| {
            let active = self.active_tab == tab;
            let icon_color = if active {
                theme::ACCENT
            } else {
                theme::TEXT_MUTED
            };

            let accent_bar: Element<'_, Message> = if active {
                container(space().width(Length::Fixed(3.0)).height(Length::Fixed(18.0)))
                    .style(theme::nav_accent_indicator)
                    .into()
            } else {
                space().width(Length::Fixed(3.0)).into()
            };

            let mut content = row![
                accent_bar,
                icons::icon(svg_bytes, 16.0, icon_color),
                text(label)
                    .font(if active {
                        theme::FONT_SEMIBOLD
                    } else {
                        theme::FONT_MEDIUM
                    })
                    .size(14)
                    .width(Length::Fill),
            ]
            .align_y(Alignment::Center)
            .spacing(10);

            if let Some((badge_text, badge_style)) = badge {
                content = content.push(
                    container(text(badge_text).font(theme::FONT_SEMIBOLD).size(11))
                        .padding([2, 8])
                        .style(badge_style),
                );
            }

            button(content)
                .padding([9, 10])
                .width(Length::Fill)
                .style(theme::nav_button(active))
                .on_press(Message::SelectTab(tab))
        };

        let console_badge: Option<NavBadge> = match &self.process_state {
            ProcessState::Running { .. } => Some(("LIVE".to_string(), theme::pill_success)),
            ProcessState::Preparing { .. } => Some(("...".to_string(), theme::pill_accent)),
            _ if !self.console_logs.is_empty() => {
                Some((self.console_logs.len().to_string(), theme::pill_muted))
            }
            _ => None,
        };

        let catalog_badge: Option<NavBadge> = if !self.installing_projects.is_empty() {
            Some((
                format!("{}...", self.installing_projects.len()),
                theme::pill_accent,
            ))
        } else {
            None
        };

        let instances_badge: Option<NavBadge> = if !self.installed_conflicts.is_empty() {
            Some((
                format!("!{}", self.installed_conflicts.len()),
                theme::pill_error,
            ))
        } else {
            Some((self.instances.len().to_string(), theme::pill_muted))
        };

        let nav_section = column![
            nav_item("Сборки", icons::LAYERS, instances_badge, Tab::Instances),
            nav_item("Каталог", icons::COMPASS, catalog_badge, Tab::Mods),
            nav_item("Консоль", icons::TERMINAL, console_badge, Tab::Console),
            nav_item(
                "Аккаунты",
                icons::USER,
                Some((self.accounts.list().len().to_string(), theme::pill_muted)),
                Tab::Accounts
            ),
            nav_item("Настройки", icons::SETTINGS, None, Tab::Settings),
        ]
        .spacing(4);

        let mut sidebar_content = column![
            brand,
            rule::horizontal(1).style(theme::divider_style),
            nav_section,
            space::vertical(),
        ]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill);

        // Compact live activity card above account footer (running game or active mod downloads)
        match &self.process_state {
            ProcessState::Running { instance_name, .. } => {
                sidebar_content = sidebar_content.push(
                    button(
                        row![
                            icons::icon(icons::PLAY, 13.0, theme::SUCCESS),
                            column![
                                text("Запущена")
                                    .font(theme::FONT_SEMIBOLD)
                                    .size(10)
                                    .color(theme::SUCCESS),
                                text(instance_name)
                                    .font(theme::FONT_MEDIUM)
                                    .size(12)
                                    .color(theme::TEXT_PRIMARY),
                            ]
                            .spacing(1)
                            .width(Length::Fill),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(theme::secondary_button)
                    .on_press(Message::SelectTab(Tab::Console)),
                );
            }
            ProcessState::Preparing { stage, .. } => {
                sidebar_content = sidebar_content.push(
                    button(
                        row![
                            icons::icon(icons::DOWNLOAD, 13.0, theme::ACCENT),
                            column![
                                text("Подготовка")
                                    .font(theme::FONT_SEMIBOLD)
                                    .size(10)
                                    .color(theme::ACCENT),
                                text(stage).size(11).color(theme::TEXT_SECONDARY),
                            ]
                            .spacing(1)
                            .width(Length::Fill),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(theme::secondary_button)
                    .on_press(Message::SelectTab(Tab::Console)),
                );
            }
            _ => {}
        }

        if let Some(mp) = &self.active_modpack_install {
            let pct = (mp.progress_ratio() * 100.0).round() as u32;
            sidebar_content = sidebar_content.push(
                button(
                    row![
                        icons::icon(icons::ARCHIVE, 14.0, theme::ACCENT),
                        column![
                            text(format!("Модпак · {pct}%"))
                                .font(theme::FONT_SEMIBOLD)
                                .size(10)
                                .color(theme::ACCENT),
                            text(&mp.title).size(11).color(theme::TEXT_SECONDARY),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(theme::secondary_button)
                .on_press(Message::SelectTab(Tab::Mods)),
            );
        }

        if !self.installing_projects.is_empty() {
            let count = self.installing_projects.len();
            let first_label = self
                .installing_projects
                .values()
                .next()
                .map(|a| format!("{} · {}", a.title, a.progress_label()))
                .unwrap_or_default();
            sidebar_content = sidebar_content.push(
                button(
                    row![
                        icons::icon(icons::DOWNLOAD, 14.0, theme::ACCENT),
                        column![
                            text(format!("Загрузки ({count})"))
                                .font(theme::FONT_SEMIBOLD)
                                .size(10)
                                .color(theme::ACCENT),
                            text(first_label).size(11).color(theme::TEXT_SECONDARY),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(theme::secondary_button)
                .on_press(Message::SelectTab(Tab::Mods)),
            );
        }

        let account_footer: Element<'_, Message> = match self.active_account() {
            Some(acc) => {
                let (kind_label, avatar_bg) = match acc.kind {
                    AccountKind::Offline => ("Offline", theme::ACCENT),
                    AccountKind::ElyBy { .. } => ("Ely.by", theme::SUCCESS),
                    AccountKind::Microsoft { .. } => ("Microsoft", theme::INFO),
                };
                let initial = acc
                    .username
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_string());

                button(
                    row![
                        container(
                            text(initial)
                                .font(theme::FONT_BOLD)
                                .size(14)
                                .color(theme::TEXT_ON_ACCENT),
                        )
                        .width(Length::Fixed(32.0))
                        .height(Length::Fixed(32.0))
                        .center_x(Length::Fixed(32.0))
                        .center_y(Length::Fixed(32.0))
                        .style(theme::avatar_circle(avatar_bg)),
                        column![
                            text(&acc.username)
                                .font(theme::FONT_SEMIBOLD)
                                .size(13)
                                .color(theme::TEXT_PRIMARY),
                            text(kind_label).size(11).color(theme::TEXT_MUTED),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([8, 10])
                .width(Length::Fill)
                .style(theme::secondary_button)
                .on_press(Message::SelectTab(Tab::Accounts))
                .into()
            }
            None => button(
                row![
                    container(icons::icon(icons::USER, 15.0, theme::TEXT_MUTED))
                        .width(Length::Fixed(32.0))
                        .height(Length::Fixed(32.0))
                        .center_x(Length::Fixed(32.0))
                        .center_y(Length::Fixed(32.0))
                        .style(theme::pill_muted),
                    column![
                        text("Войти")
                            .font(theme::FONT_SEMIBOLD)
                            .size(13)
                            .color(theme::TEXT_PRIMARY),
                        text("Выбрать аккаунт").size(11).color(theme::TEXT_MUTED),
                    ]
                    .spacing(1),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(theme::secondary_button)
            .on_press(Message::SelectTab(Tab::Accounts))
            .into(),
        };

        sidebar_content = sidebar_content
            .push(rule::horizontal(1).style(theme::divider_style))
            .push(account_footer);

        container(sidebar_content)
            .padding(Padding {
                top: 18.0,
                right: 14.0,
                bottom: 16.0,
                left: 14.0,
            })
            .width(Length::Fixed(224.0))
            .height(Length::Fill)
            .style(theme::sidebar_container)
            .into()
    }
}

fn compute_single_instance_card_meta(
    mgr: &InstanceManager,
    inst: &InstanceConfig,
) -> InstanceCardMeta {
    let mods_count = list_installed_content(mgr, &inst.id, ContentKind::Mods)
        .map(|v| v.len())
        .unwrap_or(0);
    let resourcepacks_count = list_installed_content(mgr, &inst.id, ContentKind::ResourcePacks)
        .map(|v| v.len())
        .unwrap_or(0);
    let shaders_count = list_installed_content(mgr, &inst.id, ContentKind::Shaders)
        .map(|v| v.len())
        .unwrap_or(0);
    let worlds_count = list_instance_worlds(mgr, &inst.id)
        .map(|v| v.len())
        .unwrap_or(0);
    let is_optimized_up_to_date =
        load_optimization_backup(mgr, &inst.id).is_some_and(|bak| bak.is_up_to_date_for(inst));

    InstanceCardMeta {
        mods_count,
        resourcepacks_count,
        shaders_count,
        worlds_count,
        is_optimized_up_to_date,
    }
}

fn load_all_instance_icons(
    mgr: &InstanceManager,
    instances: &[InstanceConfig],
) -> HashMap<String, CachedImage> {
    let mut map = HashMap::new();
    for inst in instances {
        if let Some(path) = mgr.icon_path(inst)
            && let Ok(bytes) = std::fs::read(&path)
            && let Some(cached) = CachedImage::from_bytes(bytes)
        {
            map.insert(inst.id.clone(), cached);
        }
    }
    map
}

fn load_instance_worlds_and_icons(
    mgr: &InstanceManager,
    instance_id: &str,
) -> (Vec<InstanceWorldEntry>, HashMap<PathBuf, CachedImage>) {
    let worlds = list_instance_worlds(mgr, instance_id).unwrap_or_default();
    let mut icons = HashMap::new();
    for w in &worlds {
        if let Some(icon_path) = &w.icon_path
            && let Ok(bytes) = std::fs::read(icon_path)
            && let Some(cached) = CachedImage::from_bytes(bytes)
        {
            icons.insert(w.path.clone(), cached);
        }
    }
    (worlds, icons)
}

fn compute_all_instance_card_meta(
    mgr: &InstanceManager,
    instances: &[InstanceConfig],
) -> HashMap<String, InstanceCardMeta> {
    instances
        .iter()
        .map(|inst| (inst.id.clone(), compute_single_instance_card_meta(mgr, inst)))
        .collect()
}

fn build_http_client(config: &AppConfig) -> HttpClient {
    match HttpClient::new(&config.proxy, &config.mirrors) {
        Ok(client) => client,
        Err(err) => {
            warn!(error = %err, "Failed to build HttpClient with configured proxy/mirrors; falling back to direct client");
            HttpClient::new(&ProxyConfig::None, &MirrorConfig::default())
                .unwrap_or_else(|_| HttpClient::direct_fallback())
        }
    }
}

fn open_path_non_blocking(path: &std::path::Path) -> std::io::Result<()> {
    open_target_non_blocking(&path.to_string_lossy())
}

fn open_target_non_blocking(target: &str) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(target);
        c
    };

    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

fn spawn_detect_hardware() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(detect_hardware)
                .await
                .unwrap_or_else(|_| detect_hardware())
        },
        Message::HardwareDetected,
    )
}

fn spawn_fetch_mc_versions(http: Arc<HttpClient>, paths: &KosterPaths) -> Task<Message> {
    let paths_c = paths.clone();

    Task::perform(
        async move {
            let manifest = fetch_version_manifest(&http, &paths_c)
                .await
                .map_err(|e| e.to_string())?;
            let releases: Vec<String> = manifest
                .versions
                .iter()
                .filter(|v| v.version_type == "release")
                .map(|v| v.id.clone())
                .collect();
            let all_versions: Vec<String> = manifest
                .versions
                .into_iter()
                .filter(|v| v.version_type == "release" || v.version_type == "snapshot")
                .map(|v| v.id)
                .collect();
            Ok((releases, all_versions))
        },
        Message::McVersionsLoaded,
    )
}

fn spawn_fetch_loader_versions(
    http: Arc<HttpClient>,
    loader: LoaderChoice,
    mc_version: String,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = async {
                match loader {
                    LoaderChoice::Vanilla => Ok(Vec::new()),
                    LoaderChoice::Fabric => {
                        let entries = fetch_fabric_loaders(&http, &mc_version)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(entries
                            .into_iter()
                            .take(25)
                            .map(|e| e.loader.version)
                            .collect())
                    }
                    LoaderChoice::Forge => fetch_forge_versions(&http, &mc_version)
                        .await
                        .map_err(|e| e.to_string()),
                    LoaderChoice::NeoForge => {
                        let versions = fetch_neoforge_versions(&http, &mc_version)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(versions.into_iter().take(25).collect())
                    }
                }
            }
            .await;

            (loader, mc_version, result)
        },
        |(loader, mc_version, result)| Message::LoaderVersionsLoaded {
            loader,
            mc_version,
            result,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_catalog_search(
    request_id: u64,
    append: bool,
    http: Arc<HttpClient>,
    config: AppConfig,
    query: String,
    mc_version: String,
    loader: ModLoader,
    kind: ContentKind,
    source: CatalogSourceFilter,
    sort: CatalogSort,
    category: CatalogCategory,
    limit: u32,
    offset: u32,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = async {
                let cf_key = resolve_curseforge_api_key(&config);

                match source {
                    CatalogSourceFilter::Modrinth => {
                        let page = search_modrinth(
                            &http,
                            &query,
                            &mc_version,
                            &loader,
                            kind,
                            sort,
                            category,
                            limit,
                            offset,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                        Ok((page.hits, page.total_hits))
                    }
                    CatalogSourceFilter::CurseForge => {
                        let Some(key) = cf_key else {
                            return Ok((Vec::new(), 0));
                        };
                        let page = search_curseforge(
                            &http,
                            &key,
                            &query,
                            &mc_version,
                            &loader,
                            kind,
                            sort,
                            category,
                            limit,
                            offset,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                        Ok((page.hits, page.total_hits))
                    }
                    CatalogSourceFilter::All => {
                        if let Some(key) = cf_key {
                            let half = (limit / 2).max(1);
                            let half_offset = offset / 2;
                            let (mr_res, cf_res) = tokio::join!(
                                search_modrinth(
                                    &http,
                                    &query,
                                    &mc_version,
                                    &loader,
                                    kind,
                                    sort,
                                    category,
                                    half,
                                    half_offset
                                ),
                                search_curseforge(
                                    &http,
                                    &key,
                                    &query,
                                    &mc_version,
                                    &loader,
                                    kind,
                                    sort,
                                    category,
                                    half,
                                    half_offset
                                ),
                            );

                            let mut mr_hits = Vec::new();
                            let mut cf_hits = Vec::new();
                            let mut total = 0_u64;
                            let mut first_err: Option<String> = None;

                            match mr_res {
                                Ok(p) => {
                                    total = total.saturating_add(p.total_hits);
                                    mr_hits = p.hits;
                                }
                                Err(err) => first_err = Some(err.to_string()),
                            }
                            match cf_res {
                                Ok(p) => {
                                    total = total.saturating_add(p.total_hits);
                                    cf_hits = p.hits;
                                }
                                Err(err) => {
                                    if first_err.is_none() {
                                        first_err = Some(err.to_string());
                                    }
                                }
                            }

                            if mr_hits.is_empty()
                                && cf_hits.is_empty()
                                && let Some(err) = first_err
                            {
                                return Err(err);
                            }

                            let mut combined = Vec::with_capacity(mr_hits.len() + cf_hits.len());
                            if sort == CatalogSort::Downloads {
                                combined.extend(mr_hits);
                                combined.extend(cf_hits);
                                combined.sort_by_key(|a| std::cmp::Reverse(a.downloads));
                            } else {
                                let mut mr_it = mr_hits.into_iter();
                                let mut cf_it = cf_hits.into_iter();
                                loop {
                                    let a = mr_it.next();
                                    let b = cf_it.next();
                                    if a.is_none() && b.is_none() {
                                        break;
                                    }
                                    if let Some(item) = a {
                                        combined.push(item);
                                    }
                                    if let Some(item) = b {
                                        combined.push(item);
                                    }
                                }
                            }

                            Ok((combined, total))
                        } else {
                            let page = search_modrinth(
                                &http,
                                &query,
                                &mc_version,
                                &loader,
                                kind,
                                sort,
                                category,
                                limit,
                                offset,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                            Ok((page.hits, page.total_hits))
                        }
                    }
                }
            }
            .await;

            (request_id, append, result)
        },
        |(request_id, append, result)| Message::CatalogSearchCompleted {
            request_id,
            append,
            result,
        },
    )
}

fn spawn_install_catalog_hit(
    key: String,
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    inst: InstanceConfig,
    hit: ModSearchHit,
    cancel: LaunchCancelToken,
) -> Task<Message> {
    let stream = iced::stream::channel(64, async move |mut output| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModInstallEvent>(64);
        let key_prog = key.clone();
        let tx_prog = tx.clone();
        let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
            let _ = tx_prog.try_send(ModInstallEvent::Progress {
                key: key_prog.clone(),
                downloaded_bytes: p.downloaded_bytes,
                total_bytes: p.total_bytes,
            });
        });

        let key_done = key.clone();
        let worker = tokio::spawn(async move {
            let res = match hit.source {
                ModSource::Modrinth => {
                    install_modrinth_project(
                        &http,
                        &mgr,
                        &inst.id,
                        &hit.id,
                        Some(&hit.title),
                        hit.icon_url.as_deref(),
                        &inst.mc_version,
                        &inst.loader,
                        hit.kind,
                        false,
                        Some(progress_cb),
                        Some(&cancel),
                    )
                    .await
                }
                ModSource::CurseForge => {
                    let Some(api_key) = resolve_curseforge_api_key(&config) else {
                        let _ = tx
                            .send(ModInstallEvent::Completed {
                                key: key_done,
                                outcome: CatalogInstallOutcome::Failed(
                                    "Отсутствует CurseForge API-ключ".to_string(),
                                ),
                            })
                            .await;
                        return;
                    };
                    let Ok(mod_id) = hit.id.parse::<u64>() else {
                        let _ = tx
                            .send(ModInstallEvent::Completed {
                                key: key_done,
                                outcome: CatalogInstallOutcome::Failed(format!(
                                    "Некорректный ID CurseForge: {}",
                                    hit.id
                                )),
                            })
                            .await;
                        return;
                    };
                    install_curseforge_content(
                        &http,
                        &api_key,
                        &mgr,
                        &inst.id,
                        mod_id,
                        &hit.title,
                        hit.icon_url.as_deref(),
                        &hit.website_url,
                        &inst.mc_version,
                        &inst.loader,
                        hit.kind,
                        Some(progress_cb),
                        Some(&cancel),
                    )
                    .await
                }
                ModSource::Local => {
                    let _ = tx
                        .send(ModInstallEvent::Completed {
                            key: key_done,
                            outcome: CatalogInstallOutcome::Failed(
                                "Нельзя установить локальный источник".to_string(),
                            ),
                        })
                        .await;
                    return;
                }
            };

            let outcome = match res {
                Ok(outcome) => CatalogInstallOutcome::Installed {
                    title: hit.title,
                    outcome,
                },
                Err(KosterError::Cancelled) => CatalogInstallOutcome::Cancelled { title: hit.title },
                Err(KosterError::ModDistributionRestricted {
                    mod_name,
                    website_url,
                }) => CatalogInstallOutcome::DistributionRestricted {
                    mod_name,
                    website_url,
                },
                Err(err) => CatalogInstallOutcome::Failed(err.to_string()),
            };

            let _ = tx
                .send(ModInstallEvent::Completed {
                    key: key_done,
                    outcome,
                })
                .await;
        });

        while let Some(ev) = rx.recv().await {
            if output.send(ev).await.is_err() {
                break;
            }
        }
        let _ = worker.await;
    });

    Task::run(stream, Message::ModInstallEvent)
}

fn spawn_fetch_images(
    http: Arc<HttpClient>,
    paths: KosterPaths,
    urls: Vec<String>,
    max_bytes: usize,
) -> Task<Message> {
    let stream = iced::stream::channel(64, async move |mut output| {
        let paths = Arc::new(paths);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, Option<Vec<u8>>)>(64);

        // Stage 1: Instant disk cache checks (never blocked by network semaphore!)
        let mut uncached = Vec::new();
        for url in urls {
            if let Some(bytes) = read_cached_image_if_present(&paths, &url, max_bytes).await {
                if output.send((url, Some(bytes))).await.is_err() {
                    return;
                }
            } else {
                uncached.push(url);
            }
        }

        if uncached.is_empty() {
            return;
        }

        // Stage 2: Parallel network fetches using shared HTTP/2 connection pool + Semaphore(12)
        let sem = Arc::new(tokio::sync::Semaphore::new(12));
        for url in uncached {
            let http = Arc::clone(&http);
            let paths = Arc::clone(&paths);
            let sem = Arc::clone(&sem);
            let tx = tx.clone();
            tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                let bytes = fetch_cached_image_bytes(&http, &paths, &url, max_bytes)
                    .await
                    .ok();
                let _ = tx.send((url, bytes)).await;
            });
        }
        drop(tx);

        while let Some(item) = rx.recv().await {
            if output.send(item).await.is_err() {
                break;
            }
        }
    });

    Task::run(stream, |(url, bytes)| Message::ImageLoaded { url, bytes })
}

fn spawn_translate_summaries(
    http: Arc<HttpClient>,
    paths: KosterPaths,
    items: Vec<(String, String)>,
) -> Task<Message> {
    let stream = iced::stream::channel(32, async move |mut output| {
        let paths = Arc::new(paths);
        let sem = Arc::new(tokio::sync::Semaphore::new(4));
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(String, String)>(32);

        for (key, orig) in items {
            let http = Arc::clone(&http);
            let paths = Arc::clone(&paths);
            let sem = Arc::clone(&sem);
            let tx = tx.clone();
            tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                if let Ok(translated) = translate_text_to_ru(&http, &paths, &orig).await
                    && translated != orig
                {
                    let _ = tx.send((key, translated)).await;
                }
            });
        }
        drop(tx);

        while let Some(pair) = rx.recv().await {
            if output.send(pair).await.is_err() {
                break;
            }
        }
    });

    Task::run(stream, |(key, translated)| {
        Message::CatalogSummaryTranslated { key, translated }
    })
}

fn spawn_translate_project_body(
    request_id: u64,
    http: Arc<HttpClient>,
    paths: KosterPaths,
    raw_md: String,
) -> Task<Message> {
    Task::perform(
        async move {
            let translated = translate_markdown_to_ru(&http, &paths, &raw_md)
                .await
                .unwrap_or(raw_md);
            (request_id, translated)
        },
        |(request_id, translated_md)| Message::ProjectBodyTranslated {
            request_id,
            translated_md,
        },
    )
}

fn spawn_fetch_project_details(
    request_id: u64,
    http: Arc<HttpClient>,
    config: AppConfig,
    source: ModSource,
    project_id: String,
    author_hint: String,
    kind: ContentKind,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = async {
                match source {
                    ModSource::Modrinth => {
                        let author = if author_hint.trim().is_empty() {
                            None
                        } else {
                            Some(author_hint.as_str())
                        };
                        fetch_modrinth_project_details(&http, &project_id, author, kind)
                            .await
                            .map_err(|e| e.to_string())
                    }
                    ModSource::CurseForge => {
                        let Some(api_key) = resolve_curseforge_api_key(&config) else {
                            return Err("Отсутствует CurseForge API-ключ".to_string());
                        };
                        let mod_id = project_id
                            .parse::<u64>()
                            .map_err(|_| format!("Некорректный ID CurseForge: {project_id}"))?;
                        fetch_curseforge_project_details(&http, &api_key, mod_id, kind)
                            .await
                            .map_err(|e| e.to_string())
                    }
                    ModSource::Local => {
                        Err("Для локальных файлов нет страницы проекта".to_string())
                    }
                }
            }
            .await;

            (request_id, result)
        },
        |(request_id, result)| Message::ProjectDetailsLoaded { request_id, result },
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_fetch_project_versions(
    request_id: u64,
    http: Arc<HttpClient>,
    config: AppConfig,
    source: ModSource,
    project_id: String,
    mc_version: String,
    loader: ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = async {
                match source {
                    ModSource::Modrinth => fetch_modrinth_project_versions(
                        &http,
                        &project_id,
                        &mc_version,
                        &loader,
                        kind,
                        include_all_mc_versions,
                    )
                    .await
                    .map_err(|e| e.to_string()),
                    ModSource::CurseForge => {
                        let Some(api_key) = resolve_curseforge_api_key(&config) else {
                            return Err("Отсутствует CurseForge API-ключ".to_string());
                        };
                        let mod_id = project_id
                            .parse::<u64>()
                            .map_err(|_| format!("Некорректный ID CurseForge: {project_id}"))?;
                        fetch_curseforge_project_versions(
                            &http,
                            &api_key,
                            mod_id,
                            &mc_version,
                            &loader,
                            kind,
                            include_all_mc_versions,
                        )
                        .await
                        .map_err(|e| e.to_string())
                    }
                    ModSource::Local => Ok(Vec::new()),
                }
            }
            .await;

            (request_id, result)
        },
        |(request_id, result)| Message::ProjectVersionsLoaded { request_id, result },
    )
}

fn spawn_fetch_cf_changelog(
    request_id: u64,
    http: Arc<HttpClient>,
    config: AppConfig,
    mod_id: u64,
    file_id: u64,
    version_id: String,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = async {
                let Some(api_key) = resolve_curseforge_api_key(&config) else {
                    return Err("Отсутствует CurseForge API-ключ".to_string());
                };
                fetch_curseforge_file_changelog(&http, &api_key, mod_id, file_id)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;

            (request_id, version_id, result)
        },
        |(request_id, version_id, result)| Message::ChangelogLoaded {
            request_id,
            version_id,
            result,
        },
    )
}

#[allow(clippy::too_many_arguments)]
async fn execute_specific_version_install(
    http: &HttpClient,
    config: &AppConfig,
    mgr: &InstanceManager,
    inst: &InstanceConfig,
    ver: &ProjectVersionItem,
    title: &str,
    slug: &str,
    icon_url: Option<&str>,
    website_url: &str,
    replace_filename: Option<&str>,
    kind: ContentKind,
    on_progress: Option<ProgressCallback>,
    cancel: Option<&LaunchCancelToken>,
) -> CatalogInstallOutcome {
    let res = match ver.source {
        ModSource::Modrinth => {
            install_modrinth_specific_version(
                http,
                mgr,
                &inst.id,
                &ver.version_id,
                if title.trim().is_empty() {
                    None
                } else {
                    Some(title)
                },
                if slug.trim().is_empty() {
                    None
                } else {
                    Some(slug)
                },
                icon_url,
                replace_filename,
                &inst.mc_version,
                &inst.loader,
                kind,
                false,
                on_progress,
                cancel,
            )
            .await
        }
        ModSource::CurseForge => {
            let Some(api_key) = resolve_curseforge_api_key(config) else {
                return CatalogInstallOutcome::Failed(
                    "Отсутствует CurseForge API-ключ".to_string(),
                );
            };
            let Ok(mod_id) = ver.project_id.parse::<u64>() else {
                return CatalogInstallOutcome::Failed(format!(
                    "Некорректный ID CurseForge: {}",
                    ver.project_id
                ));
            };
            let Ok(file_id) = ver.version_id.parse::<u64>() else {
                return CatalogInstallOutcome::Failed(format!(
                    "Некорректный ID файла CurseForge: {}",
                    ver.version_id
                ));
            };
            install_curseforge_specific_file(
                http,
                &api_key,
                mgr,
                &inst.id,
                mod_id,
                file_id,
                title,
                icon_url,
                website_url,
                replace_filename,
                &inst.mc_version,
                &inst.loader,
                kind,
                on_progress,
                cancel,
            )
            .await
        }
        ModSource::Local => {
            return CatalogInstallOutcome::Failed("Нельзя установить локальный источник".to_string());
        }
    };

    match res {
        Ok(outcome) => CatalogInstallOutcome::Installed {
            title: format!("{title} ({})", ver.version_number),
            outcome,
        },
        Err(KosterError::Cancelled) => CatalogInstallOutcome::Cancelled {
            title: title.to_string(),
        },
        Err(KosterError::ModDistributionRestricted {
            mod_name,
            website_url,
        }) => CatalogInstallOutcome::DistributionRestricted {
            mod_name,
            website_url,
        },
        Err(err) => CatalogInstallOutcome::Failed(err.to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_install_specific_version(
    key: String,
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    inst: InstanceConfig,
    ver: ProjectVersionItem,
    title: String,
    slug: String,
    icon_url: Option<String>,
    website_url: String,
    replace_filename: Option<String>,
    kind: ContentKind,
    cancel: LaunchCancelToken,
) -> Task<Message> {
    let stream = iced::stream::channel(64, async move |mut output| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModInstallEvent>(64);
        let key_prog = key.clone();
        let tx_prog = tx.clone();
        let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
            let _ = tx_prog.try_send(ModInstallEvent::Progress {
                key: key_prog.clone(),
                downloaded_bytes: p.downloaded_bytes,
                total_bytes: p.total_bytes,
            });
        });

        let key_done = key.clone();
        let worker = tokio::spawn(async move {
            let outcome = execute_specific_version_install(
                &http,
                &config,
                &mgr,
                &inst,
                &ver,
                &title,
                &slug,
                icon_url.as_deref(),
                &website_url,
                replace_filename.as_deref(),
                kind,
                Some(progress_cb),
                Some(&cancel),
            )
            .await;

            let _ = tx
                .send(ModInstallEvent::Completed {
                    key: key_done,
                    outcome,
                })
                .await;
        });

        while let Some(ev) = rx.recv().await {
            if output.send(ev).await.is_err() {
                break;
            }
        }
        let _ = worker.await;
    });

    Task::run(stream, Message::ModInstallEvent)
}

fn spawn_check_updates(
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    inst: InstanceConfig,
    kind: ContentKind,
) -> Task<Message> {
    Task::perform(
        async move {
            let cf_key = resolve_curseforge_api_key(&config);

            let (mr_res, cf_res) = tokio::join!(
                check_modrinth_updates(&http, &mgr, &inst.id, &inst.mc_version, &inst.loader, kind),
                async {
                    if let Some(key) = cf_key.as_deref() {
                        check_curseforge_updates(
                            &http,
                            key,
                            &mgr,
                            &inst.id,
                            &inst.mc_version,
                            &inst.loader,
                            kind,
                        )
                        .await
                    } else {
                        Ok(Vec::new())
                    }
                }
            );

            let mut out = Vec::new();
            let mut seen_files: HashSet<String> = HashSet::new();
            let mut first_err: Option<String> = None;

            match mr_res {
                Ok(list) => {
                    for item in list {
                        if seen_files.insert(item.installed_filename.clone()) {
                            out.push(item);
                        }
                    }
                }
                Err(err) => first_err = Some(err.to_string()),
            }

            match cf_res {
                Ok(list) => {
                    for item in list {
                        if seen_files.insert(item.installed_filename.clone()) {
                            out.push(item);
                        }
                    }
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err.to_string());
                    }
                }
            }

            if out.is_empty()
                && let Some(err) = first_err
            {
                return Err(err);
            }

            out.sort_by(|a, b| {
                a.mod_name
                    .to_ascii_lowercase()
                    .cmp(&b.mod_name.to_ascii_lowercase())
            });
            Ok(out)
        },
        Message::UpdatesChecked,
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_apply_single_update(
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    inst: InstanceConfig,
    cand: ModUpdateCandidate,
    slug: String,
    icon_url: Option<String>,
    kind: ContentKind,
) -> Task<Message> {
    let installed_filename = cand.installed_filename.clone();
    Task::perform(
        async move {
            let outcome = execute_specific_version_install(
                &http,
                &config,
                &mgr,
                &inst,
                &cand.latest_version,
                &cand.mod_name,
                &slug,
                icon_url.as_deref(),
                "",
                Some(&cand.installed_filename),
                kind,
                None,
                None,
            )
            .await;
            (installed_filename, outcome)
        },
        |(installed_filename, outcome)| Message::SingleUpdateCompleted {
            installed_filename,
            outcome,
        },
    )
}

fn spawn_apply_all_updates(
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    inst: InstanceConfig,
    batch: Vec<(ModUpdateCandidate, String, Option<String>)>,
    kind: ContentKind,
) -> Task<Message> {
    Task::perform(
        async move {
            let mut updated_filenames = Vec::new();
            let mut updated_count = 0_usize;
            let mut errors = Vec::new();

            for (cand, slug, icon_url) in batch {
                let outcome = execute_specific_version_install(
                    &http,
                    &config,
                    &mgr,
                    &inst,
                    &cand.latest_version,
                    &cand.mod_name,
                    &slug,
                    icon_url.as_deref(),
                    "",
                    Some(&cand.installed_filename),
                    kind,
                    None,
                    None,
                )
                .await;

                match outcome {
                    CatalogInstallOutcome::Installed { .. } => {
                        updated_filenames.push(cand.installed_filename);
                        updated_count += 1;
                    }
                    CatalogInstallOutcome::Cancelled { .. } => {}
                    CatalogInstallOutcome::DistributionRestricted { mod_name, .. } => {
                        errors.push(format!("{mod_name}: запрещён авто-download на CurseForge"));
                    }
                    CatalogInstallOutcome::Failed(err) => {
                        errors.push(format!("{}: {err}", cand.mod_name));
                    }
                }
            }

            (updated_filenames, updated_count, errors)
        },
        |(updated_filenames, updated_count, errors)| Message::AllUpdatesCompleted {
            updated_filenames,
            updated_count,
            errors,
        },
    )
}

fn spawn_install_optimization_mods(
    http: Arc<HttpClient>,
    mgr: InstanceManager,
    instance_id: String,
    hw: HardwareProfile,
    prefix_summary: Option<String>,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = install_optimization_mods(&http, &mgr, &instance_id, &hw)
                .await
                .map_err(|e| e.to_string());

            (prefix_summary, result)
        },
        |(prefix_summary, result)| Message::OptimizationModsFinished {
            prefix_summary,
            result,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_install_modpack_from_catalog(
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    source: ModSource,
    project_id: String,
    specific_version_id: Option<String>,
    title: String,
    icon_url: Option<String>,
    website_url: String,
    mc_version_filter: String,
    loader_filter: ModLoader,
    custom_name: Option<String>,
    cancel: LaunchCancelToken,
) -> Task<Message> {
    let stream = iced::stream::channel(64, async move |mut output| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModpackInstallEvent>(64);
        let tx_done = tx.clone();

        let worker = tokio::spawn(async move {
            let res = install_modpack_from_catalog(
                &http,
                &config,
                &mgr,
                source,
                &project_id,
                specific_version_id.as_deref(),
                &title,
                icon_url.as_deref(),
                &website_url,
                &mc_version_filter,
                &loader_filter,
                custom_name.as_deref(),
                Some(&cancel),
                Some(tx),
            )
            .await;

            let final_ev = match res {
                Ok(outcome) => ModpackInstallEvent::Finished(Box::new(outcome)),
                Err(KosterError::Cancelled) => ModpackInstallEvent::Cancelled,
                Err(err) => ModpackInstallEvent::Failed(err.to_string()),
            };
            let _ = tx_done.send(final_ev).await;
        });

        while let Some(ev) = rx.recv().await {
            if output.send(ev).await.is_err() {
                break;
            }
        }
        let _ = worker.await;
    });

    Task::run(stream, Message::ModpackInstallEvent)
}

fn spawn_install_modpack_from_file(
    http: Arc<HttpClient>,
    config: AppConfig,
    mgr: InstanceManager,
    archive_path: PathBuf,
    format: ModpackFormat,
    custom_name: Option<String>,
    cancel: LaunchCancelToken,
) -> Task<Message> {
    let stream = iced::stream::channel(64, async move |mut output| {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModpackInstallEvent>(64);
        let tx_done = tx.clone();

        let worker = tokio::spawn(async move {
            let res = match format {
                ModpackFormat::ModrinthMrpack => {
                    install_mrpack_from_file(
                        &http,
                        &config,
                        &mgr,
                        &archive_path,
                        custom_name.as_deref(),
                        Some(&cancel),
                        Some(tx),
                    )
                    .await
                }
                ModpackFormat::CurseForgeZip => match resolve_curseforge_api_key(&config) {
                    Some(api_key) => {
                        install_curseforge_pack_from_file(
                            &http,
                            &api_key,
                            &config,
                            &mgr,
                            &archive_path,
                            custom_name.as_deref(),
                            Some(&cancel),
                            Some(tx),
                        )
                        .await
                    }
                    None => Err(KosterError::ModApiKeyMissing(
                        "Для установки CurseForge-модпака (.zip) укажите бесплатный CurseForge API-ключ в Настройках.".to_string(),
                    )),
                },
            };

            let final_ev = match res {
                Ok(outcome) => ModpackInstallEvent::Finished(Box::new(outcome)),
                Err(KosterError::Cancelled) => ModpackInstallEvent::Cancelled,
                Err(err) => ModpackInstallEvent::Failed(err.to_string()),
            };
            let _ = tx_done.send(final_ev).await;
        });

        while let Some(ev) = rx.recv().await {
            if output.send(ev).await.is_err() {
                break;
            }
        }
        let _ = worker.await;
    });

    Task::run(stream, Message::ModpackInstallEvent)
}

fn spawn_manual_pickup(
    mgr: InstanceManager,
    instance_id: String,
    items: Vec<ManualDownloadItem>,
    search_dirs: Vec<PathBuf>,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                scan_and_pickup_manual_downloads(&mgr, &instance_id, &items, &search_dirs)
            })
            .await
            .map_err(|e| format!("Сбой фоновой задачи: {e}"))
            .and_then(|r| r.map_err(|e| e.to_string()))
        },
        Message::ManualPickupFinished,
    )
}

fn spawn_scan_external_launchers() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(discover_external_launchers)
                .await
                .unwrap_or_default()
        },
        Message::ExternalLaunchersScanned,
    )
}
