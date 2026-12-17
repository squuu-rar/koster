use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use koster_core::{
    Account, AccountKind, AccountStore, AppConfig, BackgroundConfig, CatalogCategory, CatalogSort,
    ContentKind, DownloadProgress, ExpectedHash, ExternalDiscovery, ExternalProfile,
    HardwareProfile, HttpClient, ImportOptions, InstallModOutcome, InstalledModEntry,
    InstalledModMeta, InstanceConfig, InstanceManager, InstanceWorldEntry, KosterError,
    LaunchCancelToken, LaunchEvent, LaunchRequest, LibrarySkinEntry, MAX_GALLERY_IMAGE_BYTES,
    MAX_ICON_BYTES, ManualDownloadItem, ManualPickupResult, MicrosoftDeviceCode, ModConflict,
    ModLoader, ModSearchHit, ModSearchPage, ModSource, ModUpdateCandidate, ModpackFormat,
    ModpackInstallEvent, ModpackPreview, ModrinthHashMatch, OptimizationBackup,
    OptimizationModSpec, OptimizationModsReport, OptimizationPlan, ProgressCallback,
    ProjectDetails, ProjectVersionItem, SkinModel, account_skin_path, analyze_installed_conflicts,
    apply_optimization_to_instance, attach_modpack_icon_from_archive, attach_modpack_icon_from_url,
    build_optimization_plan_with_mods, check_candidate_conflicts,
    check_curseforge_updates, check_modrinth_updates, clear_account_skin, clear_global_background,
    default_download_dirs, delete_instance_world, delete_library_skin, detect_hardware,
    discover_external_launchers, elyby, estimate_java_major_for_mc, fetch_cached_image_bytes,
    fetch_curseforge_file_changelog, fetch_curseforge_project_details,
    fetch_curseforge_project_versions, fetch_fabric_loaders, fetch_forge_versions,
    fetch_modrinth_project_details, fetch_modrinth_project_versions, fetch_neoforge_versions,
    fetch_version_manifest, find_and_attach_modpack_cover_by_name,
    find_recent_downloaded_skin_png, has_3d_skin_layers, has_custom_skin_loader,
    import_external_profile, import_world_from_folder, import_world_from_zip,
    index_untracked_content, inspect_custom_minecraft_folder, inspect_modpack_archive,
    install_3d_skin_layers_mod, install_curseforge_content, install_curseforge_pack_from_file,
    install_curseforge_specific_file, install_modpack_from_catalog, install_modrinth_project,
    install_modrinth_specific_version, install_mrpack_from_file, install_optimization_mods,
    install_skins_mod_preset, is_predominantly_cyrillic, list_installed_content,
    list_instance_worlds, list_library_skins, load_optimization_backup,
    lookup_modrinth_files_by_sha1, matching_library_skin_for_account,
    poll_device_code_and_authenticate, read_cached_image_if_present, refresh_cached_image_bytes,
    remove_content, resolve_curseforge_api_key, resolve_microsoft_client_id,
    revert_optimization_for_instance, run_launch_pipeline, save_skin_bytes_to_library,
    scan_and_pickup_manual_downloads, search_curseforge, search_modrinth,
    select_account_skin_from_library, select_optimization_mod_slugs, set_account_skin_from_bytes,
    set_account_skin_from_file, set_account_skin_model, set_global_background,
    start_device_code_flow, strip_appimage_env_from_std, toggle_content,
    translate_markdown_to_ru, translate_text_to_ru, validate_minecraft_skin_png,
};
use koster_p2p::{
    ClientSession, ClientStatusSnapshot, HostSession, HostStartConfig, HostStatusSnapshot,
    ModSyncReport, SharedModSpec, collect_instance_shared_mods, compare_room_mods,
    parse_minecraft_lan_port,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, State};
use tracing::{info, warn};
use uuid::Uuid;

use crate::state::AppState;

// ---------------------------------------------------------------------------
// IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct InstanceSummary {
    pub config: InstanceConfig,
    pub mods_count: usize,
    pub resourcepacks_count: usize,
    pub shaders_count: usize,
    pub worlds_count: usize,
    pub is_optimized: bool,
    pub has_icon: bool,
    pub has_background: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveConfigResult {
    pub config: AppConfig,
    pub has_curseforge_key: bool,
    pub has_microsoft_client_id: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapState {
    pub config: AppConfig,
    pub instances: Vec<InstanceSummary>,
    pub accounts: Vec<Account>,
    pub has_curseforge_key: bool,
    pub has_microsoft_client_id: bool,
    pub hardware: Option<HardwareProfile>,
    pub active_launch_instance_id: Option<String>,
    pub platform_os: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct McVersionsResponse {
    pub releases: Vec<String>,
    pub all_versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstanceContentResponse {
    pub entries: Vec<InstalledModEntry>,
    pub conflicts: Vec<ModConflict>,
    pub cached_icon_hashes: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptimizationPreviewResponse {
    pub hardware: HardwareProfile,
    pub plan: OptimizationPlan,
    pub recommended_mods: Vec<OptimizationModSpec>,
    pub backup: Option<OptimizationBackup>,
    pub is_up_to_date: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptimizationApplyResponse {
    pub instance: InstanceSummary,
    pub plan: OptimizationPlan,
    pub mods_report: Option<OptimizationModsReport>,
    pub backup: Option<OptimizationBackup>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModInstallEventPayload {
    Progress {
        key: String,
        title: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        key: String,
        title: String,
        outcome: InstallModOutcome,
    },
    Cancelled {
        key: String,
        title: String,
    },
    DistributionRestricted {
        key: String,
        mod_name: String,
        website_url: String,
    },
    Failed {
        key: String,
        title: String,
        error: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct LaunchEventEnvelope {
    pub instance_id: String,
    pub instance_name: String,
    pub event: LaunchEvent,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageCachedEvent {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ElyByLoginResponse {
    Success { account: Account },
    TwoFactorRequired,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateInstanceInput {
    pub name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub memory_mb: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateInstanceInput {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub memory_mb: Option<u32>,
    pub java_path: Option<String>,
    pub jvm_args: Vec<String>,
    pub prefer_discrete_gpu: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogSearchInput {
    pub query: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub kind: ContentKind,
    /// `"all"`, `"modrinth"`, or `"curseforge"`
    pub source: String,
    pub sort: CatalogSort,
    pub category: CatalogCategory,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallCatalogItemInput {
    pub instance_id: String,
    pub hit: ModSearchHit,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallSpecificVersionInput {
    pub instance_id: String,
    pub version: ProjectVersionItem,
    pub title: String,
    pub slug: String,
    pub icon_url: Option<String>,
    pub website_url: String,
    pub replace_filename: Option<String>,
    pub kind: ContentKind,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallCatalogModpackInput {
    pub source: ModSource,
    pub project_id: String,
    pub specific_version_id: Option<String>,
    pub title: String,
    pub icon_url: Option<String>,
    pub website_url: String,
    pub mc_version_filter: String,
    pub loader_filter: ModLoader,
    pub custom_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportExternalProfileInput {
    pub profile: ExternalProfile,
    pub new_name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub options: ImportOptions,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SummaryTranslateItem {
    pub key: String,
    pub text: String,
}

// ---------------------------------------------------------------------------
// Internal Helpers
// ---------------------------------------------------------------------------

fn compute_instance_summary(mgr: &InstanceManager, cfg: InstanceConfig) -> InstanceSummary {
    let mods_count = list_installed_content(mgr, &cfg.id, ContentKind::Mods)
        .map(|v| v.len())
        .unwrap_or(0);
    let resourcepacks_count = list_installed_content(mgr, &cfg.id, ContentKind::ResourcePacks)
        .map(|v| v.len())
        .unwrap_or(0);
    let shaders_count = list_installed_content(mgr, &cfg.id, ContentKind::Shaders)
        .map(|v| v.len())
        .unwrap_or(0);
    let worlds_count = list_instance_worlds(mgr, &cfg.id)
        .map(|v| v.len())
        .unwrap_or(0);
    let is_optimized =
        load_optimization_backup(mgr, &cfg.id).is_some_and(|bak| bak.is_up_to_date_for(&cfg));
    let has_icon = mgr.icon_path(&cfg).is_some();
    let has_background = mgr.background_path(&cfg).is_some();

    InstanceSummary {
        config: cfg,
        mods_count,
        resourcepacks_count,
        shaders_count,
        worlds_count,
        is_optimized,
        has_icon,
        has_background,
    }
}

fn sha256_url_hex(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    hex::encode(hasher.finalize())
}

fn open_path_os(target: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let candidates: [(&str, Vec<&str>); 3] = [
            ("xdg-open", vec![target]),
            ("gio", vec!["open", target]),
            ("kioclient", vec!["exec", target]),
        ];
        let mut last_err = String::new();
        for (bin, args) in candidates {
            let mut cmd = std::process::Command::new(bin);
            strip_appimage_env_from_std(&mut cmd);
            cmd.args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            match cmd.spawn() {
                Ok(_) => return Ok(()),
                Err(err) => {
                    last_err = format!("{bin}: {err}");
                }
            }
        }
        Err(format!("Не удалось открыть путь ({last_err})"))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        strip_appimage_env_from_std(&mut cmd);
        cmd.arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Не удалось открыть путь: {e}"))
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        strip_appimage_env_from_std(&mut cmd);
        cmd.arg(target)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Не удалось открыть путь: {e}"))
    }
}

// ---------------------------------------------------------------------------
// 1. Bootstrap, Config & Backgrounds
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_bootstrap_state(state: State<'_, AppState>) -> Result<BootstrapState, String> {
    let config = state.config.read().await.clone();
    let accounts = state.accounts.read().await.list().to_vec();
    let hardware = state.hardware.read().await.clone();
    let active_launch_instance_id = state.active_launch_instance_id.read().await.clone();
    let has_curseforge_key = resolve_curseforge_api_key(&config).is_some();
    let has_microsoft_client_id = resolve_microsoft_client_id(&config).is_some();

    let mgr = state.instance_manager.clone();
    let instances = tokio::task::spawn_blocking(move || -> Result<Vec<InstanceSummary>, String> {
        let raw = mgr.list().map_err(|e| e.to_string())?;
        Ok(raw
            .into_iter()
            .map(|c| compute_instance_summary(&mgr, c))
            .collect())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    Ok(BootstrapState {
        config,
        instances,
        accounts,
        has_curseforge_key,
        has_microsoft_client_id,
        hardware,
        active_launch_instance_id,
        platform_os: std::env::consts::OS,
    })
}

#[tauri::command]
pub async fn detect_hardware_cmd(state: State<'_, AppState>) -> Result<HardwareProfile, String> {
    if let Some(cached) = state.hardware.read().await.clone() {
        return Ok(cached);
    }
    let hw = tokio::task::spawn_blocking(detect_hardware)
        .await
        .map_err(|e| format!("Не удалось определить железо: {e}"))?;
    *state.hardware.write().await = Some(hw.clone());
    Ok(hw)
}

#[tauri::command]
pub async fn save_config_cmd(
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<SaveConfigResult, String> {
    config.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = config.clone();
    state.rebuild_http(&config).await;
    let has_curseforge_key = resolve_curseforge_api_key(&config).is_some();
    let has_microsoft_client_id = resolve_microsoft_client_id(&config).is_some();
    info!("Saved AppConfig via Tauri IPC and rebuilt shared HttpClient");
    Ok(SaveConfigResult {
        config,
        has_curseforge_key,
        has_microsoft_client_id,
    })
}

#[tauri::command]
pub async fn update_background_settings_cmd(
    state: State<'_, AppState>,
    background: BackgroundConfig,
) -> Result<AppConfig, String> {
    let mut cfg = state.config.read().await.clone();
    cfg.background = background;
    cfg.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = cfg.clone();
    Ok(cfg)
}

#[tauri::command]
pub async fn set_global_background_cmd(
    state: State<'_, AppState>,
    path: String,
) -> Result<AppConfig, String> {
    let paths = state.paths.clone();
    let src = PathBuf::from(path);
    let filename = tokio::task::spawn_blocking(move || set_global_background(&paths, &src))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
        .map_err(|e| e.to_string())?;

    let mut cfg = state.config.read().await.clone();
    cfg.background.preset = "custom".to_string();
    cfg.background.custom_file = Some(filename);
    cfg.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = cfg.clone();
    Ok(cfg)
}

#[tauri::command]
pub async fn clear_global_background_cmd(state: State<'_, AppState>) -> Result<AppConfig, String> {
    let mut cfg = state.config.read().await.clone();
    clear_global_background(&state.paths, &mut cfg).map_err(|e| e.to_string())?;
    cfg.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = cfg.clone();
    Ok(cfg)
}

// ---------------------------------------------------------------------------
// 2. Instances, Icons, Personal Backgrounds, Launch & Optimization
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_instances_summary(
    state: State<'_, AppState>,
) -> Result<Vec<InstanceSummary>, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let raw = mgr.list().map_err(|e| e.to_string())?;
        Ok(raw
            .into_iter()
            .map(|c| compute_instance_summary(&mgr, c))
            .collect())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn create_instance_cmd(
    state: State<'_, AppState>,
    input: CreateInstanceInput,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    let auto_opt = state.config.read().await.auto_optimize_new_instances;
    let hw_opt = state.hardware.read().await.clone();

    let summary = tokio::task::spawn_blocking(move || -> Result<InstanceSummary, String> {
        let mut created = mgr
            .create(&input.name, &input.mc_version, input.loader, input.memory_mb)
            .map_err(|e| e.to_string())?;

        if auto_opt {
            let hw = hw_opt.unwrap_or_else(detect_hardware);
            if let Ok((opt_cfg, _)) = apply_optimization_to_instance(&mgr, &created.id, &hw) {
                created = opt_cfg;
            }
        }
        Ok(compute_instance_summary(&mgr, created))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    // Persist last_selected_instance
    let mut cfg = state.config.read().await.clone();
    cfg.last_selected_instance = Some(summary.config.id.clone());
    if cfg.save(&state.paths).is_ok() {
        *state.config.write().await = cfg;
    }

    Ok(summary)
}

#[tauri::command]
pub async fn update_instance_cmd(
    state: State<'_, AppState>,
    input: UpdateInstanceInput,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || -> Result<InstanceSummary, String> {
        let mut existing = mgr.get(&input.id).map_err(|e| e.to_string())?;
        existing.name = input.name.trim().to_string();
        existing.mc_version = input.mc_version.trim().to_string();
        existing.loader = input.loader;
        existing.memory_mb = input.memory_mb;
        existing.java_path = input
            .java_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        existing.jvm_args = input.jvm_args;
        existing.prefer_discrete_gpu = input.prefer_discrete_gpu;

        mgr.update(&existing).map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, existing))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn duplicate_instance_cmd(
    state: State<'_, AppState>,
    id: String,
    new_name: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let dup = mgr.duplicate(&id, &new_name).map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, dup))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn delete_instance_cmd(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || mgr.delete(&id).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn switch_instance_to_fabric_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let mut cfg = mgr.get(&id).map_err(|e| e.to_string())?;
        cfg.loader = ModLoader::Fabric {
            version: String::new(),
        };
        mgr.update(&cfg).map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, cfg))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn set_instance_icon_cmd(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    let src = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        let updated = mgr
            .set_instance_icon(&id, &src)
            .map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, updated))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn clear_instance_icon_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let updated = mgr.clear_instance_icon(&id).map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, updated))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn auto_fetch_instance_icon_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    let id_lookup = id.clone();
    let instance = tokio::task::spawn_blocking(move || mgr.get(&id_lookup))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
        .map_err(|e| e.to_string())?;

    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let mgr_attach = state.instance_manager.clone();

    let updated = find_and_attach_modpack_cover_by_name(
        &http,
        &config,
        &mgr_attach,
        &instance.id,
        &instance.name,
        false,
    )
    .await
    .ok_or_else(|| {
        format!(
            "Не удалось найти подходящую обложку для «{}» в каталогах Modrinth и CurseForge",
            instance.name
        )
    })?;

    let mgr_summary = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || compute_instance_summary(&mgr_summary, updated))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
}

#[tauri::command]
pub async fn set_instance_background_cmd(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    let src = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        let updated = mgr
            .set_instance_background(&id, &src)
            .map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, updated))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn clear_instance_background_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let updated = mgr
            .clear_instance_background(&id)
            .map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, updated))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn select_instance_cmd(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut cfg = state.config.read().await.clone();
    if cfg.last_selected_instance.as_deref() != Some(id.as_str()) {
        cfg.last_selected_instance = Some(id);
        cfg.save(&state.paths).map_err(|e| e.to_string())?;
        *state.config.write().await = cfg;
    }
    Ok(())
}

#[tauri::command]
pub async fn open_instance_folder_cmd(
    state: State<'_, AppState>,
    id: String,
    subdir: Option<String>,
) -> Result<(), String> {
    let game_dir = state
        .instance_manager
        .game_dir(&id)
        .map_err(|e| e.to_string())?;
    let target = match subdir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some("mods") | Some("resourcepacks") | Some("shaderpacks") | Some("saves")
        | Some("config") => game_dir.join(subdir.as_deref().unwrap_or("")),
        Some(_) => return Err("Недопустимая подпапка".to_string()),
        None => game_dir,
    };
    std::fs::create_dir_all(&target).map_err(|e| format!("Не удалось создать папку: {e}"))?;
    open_path_os(&target.to_string_lossy())
}

#[tauri::command]
pub async fn open_world_folder_cmd(
    state: State<'_, AppState>,
    id: String,
    folder_name: String,
) -> Result<(), String> {
    if folder_name.contains('/') || folder_name.contains('\\') || folder_name.contains("..") {
        return Err("Некорректное имя папки мира".to_string());
    }
    let dir = state
        .instance_manager
        .game_dir(&id)
        .map_err(|e| e.to_string())?
        .join("saves")
        .join(&folder_name);
    if !dir.is_dir() {
        return Err("Папка мира не найдена".to_string());
    }
    open_path_os(&dir.to_string_lossy())
}

#[tauri::command]
pub async fn fetch_mc_versions_cmd(
    state: State<'_, AppState>,
) -> Result<McVersionsResponse, String> {
    let http = state.http_client().await;
    let manifest = fetch_version_manifest(&http, &state.paths)
        .await
        .map_err(|e| e.to_string())?;
    let releases = manifest
        .versions
        .iter()
        .filter(|v| v.version_type == "release")
        .map(|v| v.id.clone())
        .collect();
    let all_versions = manifest
        .versions
        .into_iter()
        .filter(|v| v.version_type == "release" || v.version_type == "snapshot")
        .map(|v| v.id)
        .collect();
    Ok(McVersionsResponse {
        releases,
        all_versions,
    })
}

#[tauri::command]
pub async fn fetch_loader_versions_cmd(
    state: State<'_, AppState>,
    loader: String,
    mc_version: String,
) -> Result<Vec<String>, String> {
    let http = state.http_client().await;
    match loader.trim().to_ascii_lowercase().as_str() {
        "fabric" => {
            let entries = fetch_fabric_loaders(&http, &mc_version)
                .await
                .map_err(|e| e.to_string())?;
            Ok(entries
                .into_iter()
                .take(30)
                .map(|e| e.loader.version)
                .collect())
        }
        "forge" => fetch_forge_versions(&http, &mc_version)
            .await
            .map_err(|e| e.to_string()),
        "neoforge" => {
            let versions = fetch_neoforge_versions(&http, &mc_version)
                .await
                .map_err(|e| e.to_string())?;
            Ok(versions.into_iter().take(30).collect())
        }
        _ => Ok(Vec::new()),
    }
}

#[tauri::command]
pub async fn launch_instance_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let mut cancel_guard = state.launch_cancel.lock().await;
    if cancel_guard.is_some() {
        return Err("Уже выполняется запуск или игра уже запущена".to_string());
    }

    let instance = state
        .instance_manager
        .get(&id)
        .map_err(|e| e.to_string())?;
    let config = state.config.read().await.clone();
    let active_acc_id = config
        .active_account_id
        .ok_or_else(|| "Не выбран активный аккаунт. Добавьте или выберите аккаунт в шапке.".to_string())?;
    let account = state
        .accounts
        .read()
        .await
        .get(active_acc_id)
        .cloned()
        .ok_or_else(|| "Активный аккаунт не найден".to_string())?;
    let hardware = state.hardware.read().await.clone();

    let cancel_token = LaunchCancelToken::new();
    *cancel_guard = Some(cancel_token.clone());
    drop(cancel_guard);
    *state.active_launch_instance_id.write().await = Some(instance.id.clone());
    *state.detected_lan_port.write().await = None;

    let inst_id = instance.id.clone();
    let inst_name = instance.name.clone();
    let paths = state.paths.clone();

    let request = LaunchRequest {
        paths: paths.clone(),
        config,
        instance,
        account,
        hardware,
    };

    tokio::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<LaunchEvent>(256);
        let pipeline = tokio::spawn(run_launch_pipeline(request, cancel_token, tx));

        while let Some(ev) = rx.recv().await {
            let is_started = matches!(ev, LaunchEvent::GameStarted { .. });
            let is_terminal = matches!(
                ev,
                LaunchEvent::GameExited { .. } | LaunchEvent::Failed { .. }
            );
            let detected_port = match &ev {
                LaunchEvent::LogLine { line, .. } => parse_minecraft_lan_port(line),
                _ => None,
            };

            if is_started
                && let Some(st) = tauri::Manager::try_state::<AppState>(&app)
            {
                let p_reload = paths.clone();
                if let Ok(Ok(reloaded)) =
                    tokio::task::spawn_blocking(move || AccountStore::load(&p_reload)).await
                {
                    *st.accounts.write().await = reloaded;
                }
            }

            if let Some(port) = detected_port
                && let Some(st) = tauri::Manager::try_state::<AppState>(&app)
            {
                *st.detected_lan_port.write().await = Some(port);
                if let Some(host) = st.p2p_host.lock().await.as_ref() {
                    host.set_lan_port(Some(port), true);
                }
                let _ = app.emit("koster://p2p-lan-detected", P2pLanDetectedEvent { port });
            }

            let _ = app.emit(
                "koster://launch-event",
                LaunchEventEnvelope {
                    instance_id: inst_id.clone(),
                    instance_name: inst_name.clone(),
                    event: ev,
                },
            );
            if is_terminal {
                break;
            }
        }

        let _ = pipeline.await;

        if let Some(st) = tauri::Manager::try_state::<AppState>(&app) {
            *st.launch_cancel.lock().await = None;
            *st.active_launch_instance_id.write().await = None;
            *st.detected_lan_port.write().await = None;
            if let Some(host) = st.p2p_host.lock().await.as_ref()
                && host.is_lan_port_auto_detected()
            {
                host.set_lan_port(None, false);
            }
            let p_reload = paths.clone();
            if let Ok(Ok(reloaded)) =
                tokio::task::spawn_blocking(move || AccountStore::load(&p_reload)).await
            {
                *st.accounts.write().await = reloaded;
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn stop_launch_cmd(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(token) = state.launch_cancel.lock().await.as_ref() {
        token.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn get_optimization_preview_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<OptimizationPreviewResponse, String> {
    let hw = match state.hardware.read().await.clone() {
        Some(h) => h,
        None => {
            let detected = tokio::task::spawn_blocking(detect_hardware)
                .await
                .map_err(|e| format!("Сбой определения железа: {e}"))?;
            *state.hardware.write().await = Some(detected.clone());
            detected
        }
    };

    let inst = state
        .instance_manager
        .get(&id)
        .map_err(|e| e.to_string())?;
    let is_modded = !matches!(inst.loader, ModLoader::Vanilla);
    let required_java = estimate_java_major_for_mc(&inst.mc_version);
    let active_mods = list_installed_content(&state.instance_manager, &inst.id, ContentKind::Mods)
        .map(|list| list.into_iter().filter(|e| e.enabled).count())
        .unwrap_or(0);
    let plan = build_optimization_plan_with_mods(
        &hw,
        &inst.mc_version,
        required_java,
        is_modded,
        active_mods,
    );
    let recommended_mods = select_optimization_mod_slugs(&hw, &inst.loader);
    let backup = load_optimization_backup(&state.instance_manager, &inst.id);
    let is_up_to_date = backup.as_ref().is_some_and(|b| b.is_up_to_date_for(&inst));

    Ok(OptimizationPreviewResponse {
        hardware: hw,
        plan,
        recommended_mods,
        backup,
        is_up_to_date,
    })
}

#[tauri::command]
pub async fn optimize_instance_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<OptimizationApplyResponse, String> {
    let hw = match state.hardware.read().await.clone() {
        Some(h) => h,
        None => {
            let detected = tokio::task::spawn_blocking(detect_hardware)
                .await
                .map_err(|e| format!("Сбой определения железа: {e}"))?;
            *state.hardware.write().await = Some(detected.clone());
            detected
        }
    };

    let mgr = state.instance_manager.clone();
    let id_c = id.clone();
    let hw_c = hw.clone();
    let (updated, plan) = tokio::task::spawn_blocking(move || {
        apply_optimization_to_instance(&mgr, &id_c, &hw_c).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    let mods_report = if !matches!(updated.loader, ModLoader::Vanilla) {
        let http = state.http_client().await;
        match install_optimization_mods(&http, &state.instance_manager, &updated.id, &hw).await {
            Ok(rep) => Some(rep),
            Err(err) => {
                warn!(error = %err, "Failed to install optimization mods");
                return Err(format!(
                    "Базовая оптимизация (RAM/GC/options.txt) применена, но при установке FPS-модов возникла ошибка: {err}"
                ));
            }
        }
    } else {
        None
    };

    let backup = load_optimization_backup(&state.instance_manager, &updated.id);
    let fresh = state
        .instance_manager
        .get(&updated.id)
        .unwrap_or(updated);
    let summary = compute_instance_summary(&state.instance_manager, fresh);

    Ok(OptimizationApplyResponse {
        instance: summary,
        plan,
        mods_report,
        backup,
    })
}

#[tauri::command]
pub async fn revert_optimization_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let reverted =
            revert_optimization_for_instance(&mgr, &id).map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, reverted))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

// ---------------------------------------------------------------------------
// 3. Instance Content, Conflicts, Updates & Worlds
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_instance_content_cmd(
    state: State<'_, AppState>,
    id: String,
    kind: ContentKind,
) -> Result<InstanceContentResponse, String> {
    let mgr = state.instance_manager.clone();
    let cache_dir = state.paths.cache_dir();

    tokio::task::spawn_blocking(move || -> Result<InstanceContentResponse, String> {
        let entries = list_installed_content(&mgr, &id, kind).map_err(|e| e.to_string())?;
        let conflicts = if kind == ContentKind::Mods {
            analyze_installed_conflicts(&entries)
        } else {
            Vec::new()
        };

        let mut cached_icon_hashes = HashMap::new();
        let icons_dir = cache_dir.join("icons");
        for entry in &entries {
            if let Some(url) = entry.meta.as_ref().and_then(|m| m.icon_url.as_deref()) {
                let sha = sha256_url_hex(url);
                if icons_dir.join(format!("{sha}.bin")).is_file() {
                    cached_icon_hashes.insert(url.to_string(), sha);
                }
            }
        }

        Ok(InstanceContentResponse {
            entries,
            conflicts,
            cached_icon_hashes,
        })
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn index_untracked_content_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    kind: ContentKind,
) -> Result<usize, String> {
    if kind == ContentKind::Modpacks {
        return Ok(0);
    }
    let http = state.http_client().await;
    let mgr = state.instance_manager.clone();
    index_untracked_content(&http, &mgr, &instance_id, kind)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_candidate_conflicts_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    project_id: String,
    slug: String,
    title: String,
    incompatible_ids: Vec<String>,
) -> Result<Vec<ModConflict>, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let installed = list_installed_content(&mgr, &instance_id, ContentKind::Mods)
            .map_err(|e| e.to_string())?;
        Ok(check_candidate_conflicts(
            &project_id,
            &slug,
            &title,
            &incompatible_ids,
            &installed,
        ))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn toggle_content_cmd(
    state: State<'_, AppState>,
    id: String,
    kind: ContentKind,
    filename: String,
) -> Result<InstalledModEntry, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        toggle_content(&mgr, &id, kind, &filename).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn remove_content_cmd(
    state: State<'_, AppState>,
    id: String,
    kind: ContentKind,
    filename: String,
) -> Result<(), String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        remove_content(&mgr, &id, kind, &filename).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn install_skins_preset_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<InstallModOutcome, String> {
    let http = state.http_client().await;
    install_skins_mod_preset(&http, &state.instance_manager, &id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_content_updates_cmd(
    state: State<'_, AppState>,
    id: String,
    kind: ContentKind,
) -> Result<Vec<ModUpdateCandidate>, String> {
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let inst = state
        .instance_manager
        .get(&id)
        .map_err(|e| e.to_string())?;
    let cf_key = resolve_curseforge_api_key(&config);

    let (mr_res, cf_res) = tokio::join!(
        check_modrinth_updates(
            &http,
            &state.instance_manager,
            &inst.id,
            &inst.mc_version,
            &inst.loader,
            kind
        ),
        async {
            if let Some(key) = cf_key.as_deref() {
                check_curseforge_updates(
                    &http,
                    key,
                    &state.instance_manager,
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
    let mut seen: HashSet<String> = HashSet::new();
    let mut first_err: Option<String> = None;

    match mr_res {
        Ok(list) => {
            for item in list {
                if seen.insert(item.installed_filename.clone()) {
                    out.push(item);
                }
            }
        }
        Err(e) => first_err = Some(e.to_string()),
    }
    match cf_res {
        Ok(list) => {
            for item in list {
                if seen.insert(item.installed_filename.clone()) {
                    out.push(item);
                }
            }
        }
        Err(e) => {
            if first_err.is_none() {
                first_err = Some(e.to_string());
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
}

#[tauri::command]
pub async fn apply_content_update_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    candidate: ModUpdateCandidate,
    slug: String,
    icon_url: Option<String>,
    kind: ContentKind,
) -> Result<InstallModOutcome, String> {
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let inst = state
        .instance_manager
        .get(&instance_id)
        .map_err(|e| e.to_string())?;

    execute_specific_version(
        &http,
        &config,
        &state.instance_manager,
        &inst,
        &candidate.latest_version,
        &candidate.mod_name,
        &slug,
        icon_url.as_deref(),
        "",
        Some(&candidate.installed_filename),
        kind,
        None,
        None,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_instance_worlds_cmd(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<InstanceWorldEntry>, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || list_instance_worlds(&mgr, &id).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn delete_instance_world_cmd(
    state: State<'_, AppState>,
    id: String,
    folder_name: String,
) -> Result<(), String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        delete_instance_world(&mgr, &id, &folder_name).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn import_world_zip_cmd(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<String, String> {
    let mgr = state.instance_manager.clone();
    let src = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        import_world_from_zip(&mgr, &id, &src).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn import_world_folder_cmd(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<String, String> {
    let mgr = state.instance_manager.clone();
    let src = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        import_world_from_folder(&mgr, &id, &src).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

// ---------------------------------------------------------------------------
// 4. Catalog, Project Details, Image Cache, Translation, Modpacks & Pickup
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn search_catalog_cmd(
    state: State<'_, AppState>,
    input: CatalogSearchInput,
) -> Result<ModSearchPage, String> {
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let cf_key = resolve_curseforge_api_key(&config);

    match input.source.trim().to_ascii_lowercase().as_str() {
        "modrinth" => search_modrinth(
            &http,
            &input.query,
            &input.mc_version,
            &input.loader,
            input.kind,
            input.sort,
            input.category,
            input.limit,
            input.offset,
        )
        .await
        .map_err(|e| e.to_string()),
        "curseforge" => {
            let Some(key) = cf_key else {
                return Ok(ModSearchPage::default());
            };
            search_curseforge(
                &http,
                &key,
                &input.query,
                &input.mc_version,
                &input.loader,
                input.kind,
                input.sort,
                input.category,
                input.limit,
                input.offset,
            )
            .await
            .map_err(|e| e.to_string())
        }
        _ => {
            if let Some(key) = cf_key {
                let half = (input.limit / 2).max(1);
                let half_offset = input.offset / 2;
                let (mr_res, cf_res) = tokio::join!(
                    search_modrinth(
                        &http,
                        &input.query,
                        &input.mc_version,
                        &input.loader,
                        input.kind,
                        input.sort,
                        input.category,
                        half,
                        half_offset,
                    ),
                    search_curseforge(
                        &http,
                        &key,
                        &input.query,
                        &input.mc_version,
                        &input.loader,
                        input.kind,
                        input.sort,
                        input.category,
                        half,
                        half_offset,
                    )
                );

                let mut mr_hits = Vec::new();
                let mut cf_hits = Vec::new();
                let mut total = 0_u64;
                let mut first_err = None;

                match mr_res {
                    Ok(p) => {
                        total = total.saturating_add(p.total_hits);
                        mr_hits = p.hits;
                    }
                    Err(e) => first_err = Some(e.to_string()),
                }
                match cf_res {
                    Ok(p) => {
                        total = total.saturating_add(p.total_hits);
                        cf_hits = p.hits;
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e.to_string());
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
                if input.sort == CatalogSort::Downloads {
                    combined.extend(mr_hits);
                    combined.extend(cf_hits);
                    combined.sort_by_key(|h| std::cmp::Reverse(h.downloads));
                } else {
                    let mut m_it = mr_hits.into_iter();
                    let mut c_it = cf_hits.into_iter();
                    loop {
                        let a = m_it.next();
                        let b = c_it.next();
                        match (a, b) {
                            (Some(x), Some(y)) => {
                                combined.push(x);
                                combined.push(y);
                            }
                            (Some(x), None) => combined.push(x),
                            (None, Some(y)) => combined.push(y),
                            (None, None) => break,
                        }
                    }
                }

                Ok(ModSearchPage {
                    hits: combined,
                    total_hits: total,
                })
            } else {
                search_modrinth(
                    &http,
                    &input.query,
                    &input.mc_version,
                    &input.loader,
                    input.kind,
                    input.sort,
                    input.category,
                    input.limit,
                    input.offset,
                )
                .await
                .map_err(|e| e.to_string())
            }
        }
    }
}

#[tauri::command]
pub async fn fetch_project_details_cmd(
    state: State<'_, AppState>,
    source: ModSource,
    project_id: String,
    author_hint: Option<String>,
    kind: ContentKind,
) -> Result<ProjectDetails, String> {
    let http = state.http_client().await;
    match source {
        ModSource::Modrinth => {
            let author = author_hint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            fetch_modrinth_project_details(&http, &project_id, author, kind)
                .await
                .map_err(|e| e.to_string())
        }
        ModSource::CurseForge => {
            let config = state.config.read().await.clone();
            let api_key = resolve_curseforge_api_key(&config)
                .ok_or_else(|| "Отсутствует CurseForge API-ключ".to_string())?;
            let mod_id = project_id
                .parse::<u64>()
                .map_err(|_| format!("Некорректный ID CurseForge: {project_id}"))?;
            fetch_curseforge_project_details(&http, &api_key, mod_id, kind)
                .await
                .map_err(|e| e.to_string())
        }
        ModSource::Local => Err("Для локальных файлов нет страницы проекта".to_string()),
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn fetch_project_versions_cmd(
    state: State<'_, AppState>,
    source: ModSource,
    project_id: String,
    mc_version: String,
    loader: ModLoader,
    kind: ContentKind,
    include_all_mc_versions: bool,
) -> Result<Vec<ProjectVersionItem>, String> {
    let http = state.http_client().await;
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
            let config = state.config.read().await.clone();
            let api_key = resolve_curseforge_api_key(&config)
                .ok_or_else(|| "Отсутствует CurseForge API-ключ".to_string())?;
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

#[tauri::command]
pub async fn fetch_cf_changelog_cmd(
    state: State<'_, AppState>,
    mod_id: u64,
    file_id: u64,
) -> Result<String, String> {
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let api_key = resolve_curseforge_api_key(&config)
        .ok_or_else(|| "Отсутствует CurseForge API-ключ".to_string())?;
    fetch_curseforge_file_changelog(&http, &api_key, mod_id, file_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn prefetch_images_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
    gallery: Option<bool>,
) -> Result<HashMap<String, String>, String> {
    let max_bytes = if gallery.unwrap_or(false) {
        MAX_GALLERY_IMAGE_BYTES
    } else {
        MAX_ICON_BYTES
    };
    let http = state.http_client().await;
    let paths = state.paths.clone();

    let mut immediate: HashMap<String, String> = HashMap::new();
    let mut to_download: Vec<String> = Vec::new();
    let mut dedup: HashSet<String> = HashSet::new();

    for raw in urls {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !dedup.insert(trimmed.to_string()) {
            continue;
        }
        let sha = sha256_url_hex(trimmed);
        if read_cached_image_if_present(&paths, trimmed, max_bytes)
            .await
            .is_some()
        {
            immediate.insert(trimmed.to_string(), sha);
        } else {
            to_download.push(trimmed.to_string());
        }
    }

    if !to_download.is_empty() {
        let paths_arc = Arc::new(paths);
        let sem = Arc::new(tokio::sync::Semaphore::new(12));
        for url in to_download {
            let http_c = Arc::clone(&http);
            let paths_c = Arc::clone(&paths_arc);
            let sem_c = Arc::clone(&sem);
            let app_c = app.clone();
            tokio::spawn(async move {
                let _permit = sem_c.acquire_owned().await.ok();
                if fetch_cached_image_bytes(&http_c, &paths_c, &url, max_bytes)
                    .await
                    .is_ok()
                {
                    let sha256 = sha256_url_hex(&url);
                    let _ = app_c.emit("koster://image-cached", ImageCachedEvent { url, sha256 });
                }
            });
        }
    }

    Ok(immediate)
}

#[tauri::command]
pub async fn translate_summaries_cmd(
    state: State<'_, AppState>,
    items: Vec<SummaryTranslateItem>,
) -> Result<HashMap<String, String>, String> {
    let http = state.http_client().await;
    let paths = Arc::new(state.paths.clone());
    let sem = Arc::new(tokio::sync::Semaphore::new(4));

    let mut set = tokio::task::JoinSet::new();
    for item in items {
        let text = item.text.trim().to_string();
        if text.is_empty() || is_predominantly_cyrillic(&text) {
            continue;
        }
        let http_c = Arc::clone(&http);
        let paths_c = Arc::clone(&paths);
        let sem_c = Arc::clone(&sem);
        let key = item.key;
        set.spawn(async move {
            let _permit = sem_c.acquire_owned().await.ok();
            let translated = translate_text_to_ru(&http_c, &paths_c, &text)
                .await
                .unwrap_or(text);
            (key, translated)
        });
    }

    let mut out = HashMap::new();
    while let Some(res) = set.join_next().await {
        if let Ok((k, v)) = res {
            out.insert(k, v);
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn translate_markdown_cmd(
    state: State<'_, AppState>,
    markdown: String,
) -> Result<String, String> {
    if markdown.trim().is_empty() || is_predominantly_cyrillic(&markdown) {
        return Ok(markdown);
    }
    let http = state.http_client().await;
    translate_markdown_to_ru(&http, &state.paths, &markdown)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_catalog_item_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    input: InstallCatalogItemInput,
) -> Result<String, String> {
    let key = format!("{:?}:{}", input.hit.source, input.hit.id);
    let inst = state
        .instance_manager
        .get(&input.instance_id)
        .map_err(|e| e.to_string())?;
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let mgr = state.instance_manager.clone();

    let cancel = LaunchCancelToken::new();
    {
        let mut cancels = state.mod_install_cancels.lock().await;
        if cancels.contains_key(&key) {
            return Err("Этот проект уже устанавливается".to_string());
        }
        cancels.insert(key.clone(), cancel.clone());
    }

    let key_task = key.clone();
    tokio::spawn(async move {
        let app_prog = app.clone();
        let key_prog = key_task.clone();
        let title_prog = input.hit.title.clone();
        let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
            let _ = app_prog.emit(
                "koster://mod-install-event",
                ModInstallEventPayload::Progress {
                    key: key_prog.clone(),
                    title: title_prog.clone(),
                    downloaded_bytes: p.downloaded_bytes,
                    total_bytes: p.total_bytes,
                },
            );
        });

        let hit = input.hit;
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
            ModSource::CurseForge => match resolve_curseforge_api_key(&config) {
                Some(api_key) => match hit.id.parse::<u64>() {
                    Ok(mod_id) => {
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
                    Err(_) => Err(KosterError::InvalidConfig(format!(
                        "Некорректный ID CurseForge: {}",
                        hit.id
                    ))),
                },
                None => Err(KosterError::ModApiKeyMissing(
                    "Отсутствует CurseForge API-ключ".to_string(),
                )),
            },
            ModSource::Local => Err(KosterError::InvalidConfig(
                "Нельзя установить локальный источник".to_string(),
            )),
        };

        let payload = match res {
            Ok(outcome) => ModInstallEventPayload::Completed {
                key: key_task.clone(),
                title: hit.title,
                outcome,
            },
            Err(KosterError::Cancelled) => ModInstallEventPayload::Cancelled {
                key: key_task.clone(),
                title: hit.title,
            },
            Err(KosterError::ModDistributionRestricted {
                mod_name,
                website_url,
            }) => ModInstallEventPayload::DistributionRestricted {
                key: key_task.clone(),
                mod_name,
                website_url,
            },
            Err(err) => ModInstallEventPayload::Failed {
                key: key_task.clone(),
                title: hit.title,
                error: err.to_string(),
            },
        };

        let _ = app.emit("koster://mod-install-event", payload);
        if let Some(st) = tauri::Manager::try_state::<AppState>(&app) {
            st.mod_install_cancels.lock().await.remove(&key_task);
        }
    });

    Ok(key)
}

#[tauri::command]
pub async fn install_specific_version_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    input: InstallSpecificVersionInput,
) -> Result<String, String> {
    let key = format!("{:?}:{}", input.version.source, input.version.project_id);
    let inst = state
        .instance_manager
        .get(&input.instance_id)
        .map_err(|e| e.to_string())?;
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let mgr = state.instance_manager.clone();

    let cancel = LaunchCancelToken::new();
    {
        let mut cancels = state.mod_install_cancels.lock().await;
        if cancels.contains_key(&key) {
            return Err("Этот проект уже устанавливается".to_string());
        }
        cancels.insert(key.clone(), cancel.clone());
    }

    let key_task = key.clone();
    tokio::spawn(async move {
        let app_prog = app.clone();
        let key_prog = key_task.clone();
        let title_prog = input.title.clone();
        let progress_cb: ProgressCallback = Arc::new(move |p: DownloadProgress| {
            let _ = app_prog.emit(
                "koster://mod-install-event",
                ModInstallEventPayload::Progress {
                    key: key_prog.clone(),
                    title: title_prog.clone(),
                    downloaded_bytes: p.downloaded_bytes,
                    total_bytes: p.total_bytes,
                },
            );
        });

        let res = execute_specific_version(
            &http,
            &config,
            &mgr,
            &inst,
            &input.version,
            &input.title,
            &input.slug,
            input.icon_url.as_deref(),
            &input.website_url,
            input.replace_filename.as_deref(),
            input.kind,
            Some(progress_cb),
            Some(&cancel),
        )
        .await;

        let payload = match res {
            Ok(outcome) => ModInstallEventPayload::Completed {
                key: key_task.clone(),
                title: format!("{} ({})", input.title, input.version.version_number),
                outcome,
            },
            Err(KosterError::Cancelled) => ModInstallEventPayload::Cancelled {
                key: key_task.clone(),
                title: input.title,
            },
            Err(KosterError::ModDistributionRestricted {
                mod_name,
                website_url,
            }) => ModInstallEventPayload::DistributionRestricted {
                key: key_task.clone(),
                mod_name,
                website_url,
            },
            Err(err) => ModInstallEventPayload::Failed {
                key: key_task.clone(),
                title: input.title,
                error: err.to_string(),
            },
        };

        let _ = app.emit("koster://mod-install-event", payload);
        if let Some(st) = tauri::Manager::try_state::<AppState>(&app) {
            st.mod_install_cancels.lock().await.remove(&key_task);
        }
    });

    Ok(key)
}

#[allow(clippy::too_many_arguments)]
async fn execute_specific_version(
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
) -> koster_core::Result<InstallModOutcome> {
    match ver.source {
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
            let api_key = resolve_curseforge_api_key(config).ok_or_else(|| {
                KosterError::ModApiKeyMissing("Отсутствует CurseForge API-ключ".to_string())
            })?;
            let mod_id = ver.project_id.parse::<u64>().map_err(|_| {
                KosterError::InvalidConfig(format!("Некорректный ID CurseForge: {}", ver.project_id))
            })?;
            let file_id = ver.version_id.parse::<u64>().map_err(|_| {
                KosterError::InvalidConfig(format!(
                    "Некорректный ID файла CurseForge: {}",
                    ver.version_id
                ))
            })?;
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
        ModSource::Local => Err(KosterError::InvalidConfig(
            "Нельзя установить локальный источник".to_string(),
        )),
    }
}

#[tauri::command]
pub async fn cancel_mod_install_cmd(
    state: State<'_, AppState>,
    key: String,
) -> Result<(), String> {
    if let Some(tok) = state.mod_install_cancels.lock().await.get(&key) {
        tok.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn inspect_local_modpack_cmd(path: String) -> Result<ModpackPreview, String> {
    let p = PathBuf::from(path);
    tokio::task::spawn_blocking(move || inspect_modpack_archive(&p).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn install_catalog_modpack_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    input: InstallCatalogModpackInput,
) -> Result<(), String> {
    let mut mp_guard = state.modpack_cancel.lock().await;
    if mp_guard.is_some() {
        return Err("Уже выполняется установка другого модпака".to_string());
    }
    let cancel = LaunchCancelToken::new();
    *mp_guard = Some(cancel.clone());
    drop(mp_guard);

    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let mgr = state.instance_manager.clone();

    tokio::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModpackInstallEvent>(64);
        let tx_done = tx.clone();
        let app_worker = app.clone();

        let worker = tokio::spawn(async move {
            let hint_name = input.title.clone();
            let res = install_modpack_from_catalog(
                &http,
                &config,
                &mgr,
                input.source,
                &input.project_id,
                input.specific_version_id.as_deref(),
                &input.title,
                input.icon_url.as_deref(),
                &input.website_url,
                &input.mc_version_filter,
                &input.loader_filter,
                input.custom_name.as_deref(),
                Some(&cancel),
                Some(tx),
            )
            .await;

            match res {
                Ok(outcome) => {
                    let _ = tx_done
                        .send(ModpackInstallEvent::Finished(Box::new(outcome)))
                        .await;
                }
                Err(KosterError::Cancelled) => {
                    let _ = tx_done.send(ModpackInstallEvent::Cancelled).await;
                }
                Err(KosterError::ModDistributionRestricted {
                    mod_name,
                    website_url,
                }) => {
                    let _ = app_worker.emit(
                        "koster://modpack-restricted",
                        ModpackRestrictedEvent {
                            title: mod_name,
                            website_url,
                            hint_name,
                            icon_url: input.icon_url.clone(),
                        },
                    );
                }
                Err(err) => {
                    let _ = tx_done
                        .send(ModpackInstallEvent::Failed(err.to_string()))
                        .await;
                }
            }
        });

        while let Some(ev) = rx.recv().await {
            let _ = app.emit("koster://modpack-install-event", ev);
        }
        let _ = worker.await;

        if let Some(st) = tauri::Manager::try_state::<AppState>(&app) {
            *st.modpack_cancel.lock().await = None;
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn install_local_modpack_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    custom_name: Option<String>,
    icon_url: Option<String>,
) -> Result<(), String> {
    let mut mp_guard = state.modpack_cancel.lock().await;
    if mp_guard.is_some() {
        return Err("Уже выполняется установка другого модпака".to_string());
    }

    let archive_path = PathBuf::from(&path);
    let preview_path = archive_path.clone();
    let preview = tokio::task::spawn_blocking(move || inspect_modpack_archive(&preview_path))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
        .map_err(|e| e.to_string())?;

    let cancel = LaunchCancelToken::new();
    *mp_guard = Some(cancel.clone());
    drop(mp_guard);

    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let mgr = state.instance_manager.clone();

    tokio::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<ModpackInstallEvent>(64);
        let tx_done = tx.clone();

        let worker = tokio::spawn(async move {
            let res = match preview.format {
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
                        "Для CurseForge-модпака (.zip) укажите бесплатный CurseForge API-ключ в Настройках.".to_string(),
                    )),
                },
            };

            let ev = match res {
                Ok(mut outcome) => {
                    // Priority 1: explicit catalog icon_url (e.g. via RestrictedModpackModal)
                    if let Some(url) = icon_url.as_deref().map(str::trim).filter(|u| !u.is_empty())
                        && let Some(updated) =
                            attach_modpack_icon_from_url(&http, &mgr, &outcome.instance.id, url)
                                .await
                    {
                        outcome.instance = updated;
                    }

                    // Priority 2: embedded icon.png / pack.png / logo.png inside the modpack archive
                    if outcome.instance.icon_file.is_none()
                        && let Some(updated) = attach_modpack_icon_from_archive(
                            &mgr,
                            &outcome.instance.id,
                            &archive_path,
                        )
                        .await
                    {
                        outcome.instance = updated;
                    }

                    // Priority 3: fast catalog cover lookup by exact/base pack title
                    if outcome.instance.icon_file.is_none()
                        && let Some(updated) = find_and_attach_modpack_cover_by_name(
                            &http,
                            &config,
                            &mgr,
                            &outcome.instance.id,
                            &outcome.instance.name,
                            true,
                        )
                        .await
                    {
                        outcome.instance = updated;
                    }

                    ModpackInstallEvent::Finished(Box::new(outcome))
                }
                Err(KosterError::Cancelled) => ModpackInstallEvent::Cancelled,
                Err(err) => ModpackInstallEvent::Failed(err.to_string()),
            };
            let _ = tx_done.send(ev).await;
        });

        while let Some(ev) = rx.recv().await {
            let _ = app.emit("koster://modpack-install-event", ev);
        }
        let _ = worker.await;

        if let Some(st) = tauri::Manager::try_state::<AppState>(&app) {
            *st.modpack_cancel.lock().await = None;
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn cancel_modpack_install_cmd(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(tok) = state.modpack_cancel.lock().await.as_ref() {
        tok.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn pickup_manual_downloads_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    pending: Vec<ManualDownloadItem>,
    extra_dir: Option<String>,
) -> Result<ManualPickupResult, String> {
    let search_dirs = if let Some(dir) = extra_dir.filter(|s| !s.trim().is_empty()) {
        vec![PathBuf::from(dir)]
    } else {
        default_download_dirs()
    };
    if search_dirs.is_empty() {
        return Err(
            "Не удалось определить папку «Загрузки» — укажите папку вручную.".to_string(),
        );
    }
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        scan_and_pickup_manual_downloads(&mgr, &instance_id, &pending, &search_dirs)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

// ---------------------------------------------------------------------------
// 5. Accounts (Offline + Ely.by + Skin)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_accounts_cmd(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    Ok(state.accounts.read().await.list().to_vec())
}

#[tauri::command]
pub async fn add_offline_account_cmd(
    state: State<'_, AppState>,
    username: String,
) -> Result<Account, String> {
    let mut updated = state.accounts.read().await.clone();
    let acc = updated
        .add_offline(&username)
        .map_err(|e| e.to_string())?
        .clone();
    updated.save(&state.paths).map_err(|e| e.to_string())?;
    *state.accounts.write().await = updated;

    // Auto-select if no active account yet
    let mut cfg = state.config.read().await.clone();
    if cfg.active_account_id.is_none() {
        cfg.active_account_id = Some(acc.id);
        if cfg.save(&state.paths).is_ok() {
            *state.config.write().await = cfg;
        }
    }
    Ok(acc)
}

#[tauri::command]
pub async fn login_elyby_cmd(
    state: State<'_, AppState>,
    username: String,
    password: String,
    totp: Option<String>,
) -> Result<ElyByLoginResponse, String> {
    let http = state.http_client().await;
    let client_token = Uuid::new_v4().to_string();
    let totp_opt = totp
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match elyby::authenticate(&http, &username, &password, totp_opt, &client_token).await {
        Ok(acc) => {
            let mut updated = state.accounts.read().await.clone();
            let saved_id = updated.upsert_elyby(acc.clone());
            let saved = updated.get(saved_id).cloned().unwrap_or(acc);
            updated.save(&state.paths).map_err(|e| e.to_string())?;
            *state.accounts.write().await = updated;

            let mut cfg = state.config.read().await.clone();
            cfg.active_account_id = Some(saved.id);
            if cfg.save(&state.paths).is_ok() {
                *state.config.write().await = cfg;
            }
            Ok(ElyByLoginResponse::Success { account: saved })
        }
        Err(KosterError::TwoFactorRequired) => Ok(ElyByLoginResponse::TwoFactorRequired),
        Err(err) => Err(err.to_string()),
    }
}

#[tauri::command]
pub async fn select_active_account_cmd(
    state: State<'_, AppState>,
    id: Uuid,
) -> Result<AppConfig, String> {
    if state.accounts.read().await.get(id).is_none() {
        return Err("Аккаунт не найден".to_string());
    }
    let mut cfg = state.config.read().await.clone();
    cfg.active_account_id = Some(id);
    cfg.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = cfg.clone();
    Ok(cfg)
}

#[tauri::command]
pub async fn delete_account_cmd(state: State<'_, AppState>, id: Uuid) -> Result<AppConfig, String> {
    let mut updated = state.accounts.read().await.clone();
    updated.remove(id).map_err(|e| e.to_string())?;
    updated.save(&state.paths).map_err(|e| e.to_string())?;
    let next_active = updated.list().first().map(|a| a.id);
    *state.accounts.write().await = updated;

    let mut cfg = state.config.read().await.clone();
    if cfg.active_account_id == Some(id) {
        cfg.active_account_id = next_active;
        cfg.save(&state.paths).map_err(|e| e.to_string())?;
        *state.config.write().await = cfg.clone();
    }
    Ok(cfg)
}

#[derive(Debug, Deserialize)]
struct ElyByTexturesResp {
    #[serde(rename = "SKIN")]
    skin: Option<ElyBySkinEntry>,
}

#[derive(Debug, Deserialize)]
struct ElyBySkinEntry {
    url: String,
    #[serde(default)]
    metadata: Option<ElyBySkinMetadata>,
}

#[derive(Debug, Deserialize)]
struct ElyBySkinMetadata {
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountSkinInfo {
    pub account_id: Uuid,
    /// `"local"`, `"ely_by"`, `"microsoft"`, or `"default"`
    pub source: String,
    /// Path relative to `koster://localhost/`, e.g. `"account-skin/<uuid>"` or `"cached-image/<sha256>"`
    pub koster_path: Option<String>,
    pub model: SkinModel,
    /// Filename inside `<data_dir>/skins/library/` matching the active local skin, if any.
    pub active_library_filename: Option<String>,
    /// Cached `koster://` path of the account's native Ely.by / Microsoft skin —
    /// always populated when available, even while a local skin override is active.
    pub remote_koster_path: Option<String>,
    pub remote_model: Option<SkinModel>,
    pub remote_source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElyBySkinLookup {
    pub nickname: String,
    pub koster_path: String,
    pub model: SkinModel,
    pub width: u32,
    pub height: u32,
}

fn parse_elyby_skin_model(meta: Option<&ElyBySkinMetadata>) -> SkinModel {
    if meta
        .and_then(|m| m.model.as_deref())
        .is_some_and(|m| m.eq_ignore_ascii_case("slim"))
    {
        SkinModel::Slim
    } else {
        SkinModel::Classic
    }
}

async fn resolve_remote_account_skin(
    state: &AppState,
    acc: &Account,
    force_refresh: bool,
) -> (Option<String>, Option<SkinModel>, Option<String>) {
    if matches!(acc.kind, AccountKind::ElyBy { .. }) {
        let http = state.http_client().await;
        let url = format!(
            "https://skinsystem.ely.by/textures/{}",
            koster_core::percent_encode(acc.username.trim())
        );
        if let Ok(resp) = http.get_json::<ElyByTexturesResp>(&url).await
            && let Some(skin) = resp.skin
        {
            let model = parse_elyby_skin_model(skin.metadata.as_ref());
            let fetched = if force_refresh {
                refresh_cached_image_bytes(&http, &state.paths, &skin.url, MAX_ICON_BYTES).await
            } else {
                fetch_cached_image_bytes(&http, &state.paths, &skin.url, MAX_ICON_BYTES).await
            };
            if fetched.is_ok() {
                let sha = sha256_url_hex(&skin.url);
                return (
                    Some(format!("cached-image/{sha}")),
                    Some(model),
                    Some("ely_by".to_string()),
                );
            }
        }
    }

    if let AccountKind::Microsoft {
        official_skin_url: Some(skin_url),
        ..
    } = &acc.kind
    {
        let http = state.http_client().await;
        let fetched = if force_refresh {
            refresh_cached_image_bytes(&http, &state.paths, skin_url, MAX_ICON_BYTES).await
        } else {
            fetch_cached_image_bytes(&http, &state.paths, skin_url, MAX_ICON_BYTES).await
        };
        if fetched.is_ok() {
            let sha = sha256_url_hex(skin_url);
            return (
                Some(format!("cached-image/{sha}")),
                Some(acc.skin_model),
                Some("microsoft".to_string()),
            );
        }
    }

    (None, None, None)
}

#[tauri::command]
pub async fn fetch_elyby_skin_url_cmd(
    state: State<'_, AppState>,
    username: String,
) -> Result<Option<String>, String> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let http = state.http_client().await;
    let url = format!(
        "https://skinsystem.ely.by/textures/{}",
        koster_core::percent_encode(trimmed)
    );
    match http.get_json::<ElyByTexturesResp>(&url).await {
        Ok(resp) => Ok(resp.skin.map(|s| s.url)),
        Err(_) => Ok(None),
    }
}

#[tauri::command]
pub async fn resolve_account_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    force_refresh: Option<bool>,
) -> Result<AccountSkinInfo, String> {
    let Some(acc) = state.accounts.read().await.get(account_id).cloned() else {
        return Err("Аккаунт не найден".to_string());
    };

    let (remote_koster_path, remote_model, remote_source) =
        resolve_remote_account_skin(&state, &acc, force_refresh.unwrap_or(false)).await;

    let paths_for_local = state.paths.clone();
    let acc_for_local = acc.clone();
    let (has_local, active_library_filename) = tokio::task::spawn_blocking(move || {
        let has_local = account_skin_path(&paths_for_local, &acc_for_local).is_some();
        let matched = if has_local {
            matching_library_skin_for_account(&paths_for_local, &acc_for_local)
        } else {
            None
        };
        (has_local, matched)
    })
    .await
    .unwrap_or((false, None));

    if has_local {
        return Ok(AccountSkinInfo {
            account_id: acc.id,
            source: "local".to_string(),
            koster_path: Some(format!("account-skin/{}", acc.id)),
            model: acc.skin_model,
            active_library_filename,
            remote_koster_path,
            remote_model,
            remote_source,
        });
    }

    if let (Some(r_path), Some(r_source)) = (remote_koster_path.clone(), remote_source.clone()) {
        return Ok(AccountSkinInfo {
            account_id: acc.id,
            source: r_source,
            koster_path: Some(r_path),
            model: remote_model.unwrap_or(acc.skin_model),
            active_library_filename: None,
            remote_koster_path,
            remote_model,
            remote_source,
        });
    }

    Ok(AccountSkinInfo {
        account_id: acc.id,
        source: "default".to_string(),
        koster_path: None,
        model: acc.skin_model,
        active_library_filename: None,
        remote_koster_path: None,
        remote_model: None,
        remote_source: None,
    })
}

#[tauri::command]
pub async fn start_microsoft_login_cmd(
    state: State<'_, AppState>,
) -> Result<MicrosoftDeviceCode, String> {
    let config = state.config.read().await.clone();
    let Some(client_id) = resolve_microsoft_client_id(&config) else {
        return Err(
            "Не указан Microsoft Azure Client ID. Укажите его в Настройках → Сеть и API."
                .to_string(),
        );
    };
    let http = state.http_client().await;
    start_device_code_flow(&http, &client_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn complete_microsoft_login_cmd(
    state: State<'_, AppState>,
    device_code: String,
    interval: u64,
    expires_in: u64,
) -> Result<Account, String> {
    let config = state.config.read().await.clone();
    let Some(client_id) = resolve_microsoft_client_id(&config) else {
        return Err("Не указан Microsoft Azure Client ID.".to_string());
    };

    let attempt_id = state.microsoft_login_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let cancel = LaunchCancelToken::new();
    {
        let mut slot = state.microsoft_login_cancel.lock().await;
        if let Some((_, prev)) = slot.take() {
            prev.cancel();
        }
        *slot = Some((attempt_id, cancel.clone()));
    }

    let http = state.http_client().await;
    let res = poll_device_code_and_authenticate(
        &http,
        &client_id,
        &device_code,
        interval,
        expires_in,
        Some(&cancel),
    )
    .await;

    {
        let mut slot = state.microsoft_login_cancel.lock().await;
        if slot.as_ref().is_some_and(|(id, _)| *id == attempt_id) {
            *slot = None;
        }
    }

    let auth = res.map_err(|e| e.to_string())?;

    let mut updated_accounts = state.accounts.read().await.clone();
    let saved = updated_accounts
        .upsert_microsoft(
            auth.username,
            auth.mc_uuid,
            auth.msa_refresh_token,
            auth.mc_access_token,
            auth.expires_at_unix,
            auth.official_skin_url,
        )
        .clone();
    updated_accounts
        .save(&state.paths)
        .map_err(|e| e.to_string())?;
    *state.accounts.write().await = updated_accounts;

    let mut next_cfg = state.config.read().await.clone();
    next_cfg.active_account_id = Some(saved.id);
    next_cfg.save(&state.paths).map_err(|e| e.to_string())?;
    *state.config.write().await = next_cfg;

    Ok(saved)
}

#[tauri::command]
pub async fn cancel_microsoft_login_cmd(state: State<'_, AppState>) -> Result<(), String> {
    let mut slot = state.microsoft_login_cancel.lock().await;
    if let Some((_, tok)) = slot.take() {
        tok.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn list_skin_library_cmd(
    state: State<'_, AppState>,
) -> Result<Vec<LibrarySkinEntry>, String> {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || list_library_skins(&paths).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn upload_account_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    path: String,
    model: SkinModel,
) -> Result<Account, String> {
    let paths = state.paths.clone();
    let mut store = state.accounts.read().await.clone();
    let src = PathBuf::from(path);
    let (updated_store, updated_acc) = tokio::task::spawn_blocking(move || {
        let (acc, _lib) = set_account_skin_from_file(&paths, &mut store, account_id, &src, model)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>((store, acc))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    *state.accounts.write().await = updated_store;
    Ok(updated_acc)
}

#[tauri::command]
pub async fn select_library_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    filename: String,
    model: SkinModel,
) -> Result<Account, String> {
    let paths = state.paths.clone();
    let mut store = state.accounts.read().await.clone();
    let (updated_store, updated_acc) = tokio::task::spawn_blocking(move || {
        let acc =
            select_account_skin_from_library(&paths, &mut store, account_id, &filename, model)
                .map_err(|e| e.to_string())?;
        Ok::<_, String>((store, acc))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    *state.accounts.write().await = updated_store;
    Ok(updated_acc)
}

#[tauri::command]
pub async fn set_account_skin_model_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    model: SkinModel,
) -> Result<Account, String> {
    let paths = state.paths.clone();
    let mut store = state.accounts.read().await.clone();
    let (updated_store, updated_acc) = tokio::task::spawn_blocking(move || {
        let acc = set_account_skin_model(&paths, &mut store, account_id, model)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>((store, acc))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    *state.accounts.write().await = updated_store;
    Ok(updated_acc)
}

#[tauri::command]
pub async fn clear_account_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
) -> Result<Account, String> {
    let paths = state.paths.clone();
    let mut store = state.accounts.read().await.clone();
    let (updated_store, updated_acc) = tokio::task::spawn_blocking(move || {
        let acc =
            clear_account_skin(&paths, &mut store, account_id).map_err(|e| e.to_string())?;
        Ok::<_, String>((store, acc))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    *state.accounts.write().await = updated_store;
    Ok(updated_acc)
}

#[tauri::command]
pub async fn delete_library_skin_cmd(
    state: State<'_, AppState>,
    filename: String,
) -> Result<(), String> {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        delete_library_skin(&paths, &filename).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn lookup_elyby_skin_cmd(
    state: State<'_, AppState>,
    nickname: String,
) -> Result<ElyBySkinLookup, String> {
    let trimmed = nickname.trim();
    if trimmed.is_empty() {
        return Err("Введите ник игрока на Ely.by".to_string());
    }
    let http = state.http_client().await;
    let url = format!(
        "https://skinsystem.ely.by/textures/{}",
        koster_core::percent_encode(trimmed)
    );
    let resp = http
        .get_json::<ElyByTexturesResp>(&url)
        .await
        .map_err(|_| format!("Скин для ника «{trimmed}» не найден на Ely.by"))?;
    let Some(skin) = resp.skin else {
        return Err(format!("У игрока «{trimmed}» не установлен скин на Ely.by"));
    };
    let model = parse_elyby_skin_model(skin.metadata.as_ref());
    let bytes = refresh_cached_image_bytes(&http, &state.paths, &skin.url, MAX_ICON_BYTES)
        .await
        .map_err(|e| format!("Не удалось скачать текстуру скина с Ely.by: {e}"))?;
    let (width, height) = validate_minecraft_skin_png(&bytes).map_err(|e| e.to_string())?;
    let sha = sha256_url_hex(&skin.url);

    Ok(ElyBySkinLookup {
        nickname: trimmed.to_string(),
        koster_path: format!("cached-image/{sha}"),
        model,
        width,
        height,
    })
}

#[tauri::command]
pub async fn import_elyby_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    nickname: String,
    apply_to_account: bool,
) -> Result<LibrarySkinEntry, String> {
    let trimmed = nickname.trim();
    if trimmed.is_empty() {
        return Err("Введите ник игрока на Ely.by".to_string());
    }
    let http = state.http_client().await;
    let url = format!(
        "https://skinsystem.ely.by/textures/{}",
        koster_core::percent_encode(trimmed)
    );
    let resp = http
        .get_json::<ElyByTexturesResp>(&url)
        .await
        .map_err(|_| format!("Скин для ника «{trimmed}» не найден на Ely.by"))?;
    let Some(skin) = resp.skin else {
        return Err(format!("У игрока «{trimmed}» не установлен скин на Ely.by"));
    };
    let model = parse_elyby_skin_model(skin.metadata.as_ref());
    let bytes = refresh_cached_image_bytes(&http, &state.paths, &skin.url, MAX_ICON_BYTES)
        .await
        .map_err(|e| format!("Не удалось скачать текстуру скина с Ely.by: {e}"))?;
    let (width, height) = validate_minecraft_skin_png(&bytes).map_err(|e| e.to_string())?;
    let size_bytes = bytes.len() as u64;

    let stem = format!("ely_{trimmed}");
    let paths = state.paths.clone();

    if apply_to_account {
        let mut store = state.accounts.read().await.clone();
        let (updated_store, lib_filename) = tokio::task::spawn_blocking(move || {
            let (_acc, lib_name) = set_account_skin_from_bytes(
                &paths,
                &mut store,
                account_id,
                &stem,
                &bytes,
                model,
            )
            .map_err(|e| e.to_string())?;
            Ok::<_, String>((store, lib_name))
        })
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

        *state.accounts.write().await = updated_store;
        let display_name = std::path::Path::new(&lib_filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&lib_filename)
            .replace(['_', '-'], " ");
        return Ok(LibrarySkinEntry {
            filename: lib_filename,
            display_name,
            width,
            height,
            size_bytes,
        });
    }

    tokio::task::spawn_blocking(move || {
        save_skin_bytes_to_library(&paths, &stem, &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn save_account_remote_skin_to_library_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
) -> Result<LibrarySkinEntry, String> {
    let Some(acc) = state.accounts.read().await.get(account_id).cloned() else {
        return Err("Аккаунт не найден".to_string());
    };

    let http = state.http_client().await;
    let (skin_url, stem) = match &acc.kind {
        AccountKind::ElyBy { .. } => {
            let url = format!(
                "https://skinsystem.ely.by/textures/{}",
                koster_core::percent_encode(acc.username.trim())
            );
            let resp = http
                .get_json::<ElyByTexturesResp>(&url)
                .await
                .map_err(|_| "Не удалось загрузить текущий скин с Ely.by".to_string())?;
            let Some(skin) = resp.skin else {
                return Err("На вашем профиле Ely.by сейчас не установлен скин".to_string());
            };
            (skin.url, format!("{}_ely", acc.username.trim()))
        }
        AccountKind::Microsoft {
            official_skin_url: Some(url),
            ..
        } => (url.clone(), format!("{}_mojang", acc.username.trim())),
        _ => {
            return Err("У этого аккаунта нет облачного скина Ely.by или Microsoft".to_string());
        }
    };

    let bytes = refresh_cached_image_bytes(&http, &state.paths, &skin_url, MAX_ICON_BYTES)
        .await
        .map_err(|e| format!("Не удалось скачать текстуру скина: {e}"))?;
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        save_skin_bytes_to_library(&paths, &stem, &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

#[tauri::command]
pub async fn pickup_downloaded_skin_cmd(
    state: State<'_, AppState>,
    account_id: Uuid,
    model: SkinModel,
) -> Result<Account, String> {
    let paths = state.paths.clone();
    let mut store = state.accounts.read().await.clone();
    let (updated_store, updated_acc) = tokio::task::spawn_blocking(move || {
        let dirs = default_download_dirs();
        let Some(found) = find_recent_downloaded_skin_png(&dirs, 20 * 60) else {
            return Err(
                "В папке «Загрузки» не найден свежий PNG-скин Minecraft (64×64 / 64×32 за последние 20 минут). Скачайте скин с Ely.by или выберите файл вручную."
                    .to_string(),
            );
        };
        let (acc, _lib) =
            set_account_skin_from_file(&paths, &mut store, account_id, &found, model)
                .map_err(|e| e.to_string())?;
        Ok::<_, String>((store, acc))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))??;

    *state.accounts.write().await = updated_store;
    Ok(updated_acc)
}

#[tauri::command]
pub async fn check_instance_has_csl_cmd(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<bool, String> {
    let game_dir = state
        .instance_manager
        .game_dir(&instance_id)
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || has_custom_skin_loader(&game_dir))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
}

#[tauri::command]
pub async fn check_instance_has_3d_skins_cmd(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<bool, String> {
    let game_dir = state
        .instance_manager
        .game_dir(&instance_id)
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || has_3d_skin_layers(&game_dir))
        .await
        .map_err(|e| format!("Сбой фоновой задачи: {e}"))
}

#[tauri::command]
pub async fn install_3d_skins_mod_cmd(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<InstallModOutcome, String> {
    let http = state.http_client().await;
    let mgr = state.instance_manager.clone();
    install_3d_skin_layers_mod(&http, &mgr, &instance_id)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 6. External Launcher Importer
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn discover_external_launchers_cmd() -> Result<ExternalDiscovery, String> {
    tokio::task::spawn_blocking(discover_external_launchers)
        .await
        .map_err(|e| format!("Сбой сканирования лаунчеров: {e}"))
}

#[tauri::command]
pub async fn inspect_custom_folder_cmd(path: String) -> Result<ExternalProfile, String> {
    let p = PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        inspect_custom_minecraft_folder(&p).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Сбой анализа папки: {e}"))?
}

#[tauri::command]
pub async fn import_external_profile_cmd(
    state: State<'_, AppState>,
    input: ImportExternalProfileInput,
) -> Result<InstanceSummary, String> {
    let mgr = state.instance_manager.clone();
    tokio::task::spawn_blocking(move || {
        let created = import_external_profile(
            &mgr,
            &input.profile,
            &input.new_name,
            &input.mc_version,
            input.loader,
            &input.options,
        )
        .map_err(|e| e.to_string())?;
        Ok(compute_instance_summary(&mgr, created))
    })
    .await
    .map_err(|e| format!("Сбой фоновой задачи: {e}"))?
}

// ---------------------------------------------------------------------------
// 7. P2P Multiplayer with Friends (iroh 1.7 + Mod Sync)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct P2pLanDetectedEvent {
    pub port: u16,
}

#[derive(Debug, Clone, Serialize)]
pub struct P2pUiState {
    pub host: Option<HostStatusSnapshot>,
    pub client: Option<ClientStatusSnapshot>,
    pub detected_lan_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub struct P2pSyncProgressEvent {
    pub current: usize,
    pub total: usize,
    pub mod_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct P2pModSyncInstallResult {
    pub installed: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
    pub restricted: Vec<ManualDownloadItem>,
}

#[tauri::command]
pub async fn p2p_get_state_cmd(state: State<'_, AppState>) -> Result<P2pUiState, String> {
    let host = {
        let guard = state.p2p_host.lock().await;
        match guard.as_ref() {
            Some(h) => Some(h.status().await),
            None => None,
        }
    };
    let client = {
        let guard = state.p2p_client.lock().await;
        match guard.as_ref() {
            Some(c) => Some(c.status().await),
            None => None,
        }
    };
    let detected_lan_port = *state.detected_lan_port.read().await;
    Ok(P2pUiState {
        host,
        client,
        detected_lan_port,
    })
}

#[tauri::command]
pub async fn p2p_start_host_cmd(
    state: State<'_, AppState>,
    instance_id: String,
    manual_port: Option<u16>,
) -> Result<HostStatusSnapshot, String> {
    if let Some(p) = manual_port
        && p < 1024
    {
        return Err("Порт Minecraft LAN должен быть в диапазоне 1024..65535".to_string());
    }

    // Stop any previous host session cleanly first
    let prev = state.p2p_host.lock().await.take();
    if let Some(old) = prev {
        old.stop().await;
    }

    let inst = state
        .instance_manager
        .get(&instance_id)
        .map_err(|e| e.to_string())?;

    let host_name = {
        let cfg = state.config.read().await;
        let accounts = state.accounts.read().await;
        cfg.active_account_id
            .and_then(|id| accounts.get(id))
            .map(|a| a.username.clone())
            .unwrap_or_else(|| "Хост".to_string())
    };

    let mgr = state.instance_manager.clone();
    let inst_id_c = inst.id.clone();
    let mods = tokio::task::spawn_blocking(move || collect_instance_shared_mods(&mgr, &inst_id_c))
        .await
        .map_err(|e| format!("Сбой сканирования модов сборки: {e}"))?
        .map_err(|e| e.to_string())?;

    let detected_port = *state.detected_lan_port.read().await;
    let (initial_lan_port, lan_port_auto_detected) = match manual_port {
        Some(p) => (Some(p), false),
        None => (detected_port, detected_port.is_some()),
    };

    let session = HostSession::start(HostStartConfig {
        instance_id: inst.id,
        host_name,
        room_name: inst.name,
        mc_version: inst.mc_version,
        loader: inst.loader,
        mods,
        initial_lan_port,
        lan_port_auto_detected,
    })
    .await
    .map_err(|e| e.to_string())?;

    let snapshot = session.status().await;
    *state.p2p_host.lock().await = Some(session);
    Ok(snapshot)
}

#[tauri::command]
pub async fn p2p_set_host_lan_port_cmd(
    state: State<'_, AppState>,
    port: Option<u16>,
) -> Result<HostStatusSnapshot, String> {
    if let Some(p) = port
        && p < 1024
    {
        return Err("Порт Minecraft LAN должен быть в диапазоне 1024..65535".to_string());
    }
    let guard = state.p2p_host.lock().await;
    let Some(host) = guard.as_ref() else {
        return Err("Комната хоста не запущена".to_string());
    };
    host.set_lan_port(port, false);
    Ok(host.status().await)
}

#[tauri::command]
pub async fn p2p_stop_host_cmd(state: State<'_, AppState>) -> Result<(), String> {
    let prev = state.p2p_host.lock().await.take();
    if let Some(session) = prev {
        session.stop().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn p2p_connect_client_cmd(
    state: State<'_, AppState>,
    room_key: String,
) -> Result<ClientStatusSnapshot, String> {
    let prev = state.p2p_client.lock().await.take();
    if let Some(old) = prev {
        old.disconnect().await;
    }

    let player_name = {
        let cfg = state.config.read().await;
        let accounts = state.accounts.read().await;
        cfg.active_account_id
            .and_then(|id| accounts.get(id))
            .map(|a| a.username.clone())
            .unwrap_or_else(|| "Игрок".to_string())
    };

    let session = ClientSession::connect(
        &room_key,
        player_name,
        env!("CARGO_PKG_VERSION").to_string(),
    )
    .await
    .map_err(|e| e.to_string())?;

    let snapshot = session.status().await;
    *state.p2p_client.lock().await = Some(session);
    Ok(snapshot)
}

#[tauri::command]
pub async fn p2p_disconnect_client_cmd(state: State<'_, AppState>) -> Result<(), String> {
    let prev = state.p2p_client.lock().await.take();
    if let Some(session) = prev {
        session.disconnect().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn p2p_compare_mods_cmd(
    state: State<'_, AppState>,
    instance_id: String,
) -> Result<ModSyncReport, String> {
    let manifest = {
        let guard = state.p2p_client.lock().await;
        let Some(client) = guard.as_ref() else {
            return Err("Нет активного подключения к комнате друга".to_string());
        };
        client.status().await.manifest
    };

    let inst = state
        .instance_manager
        .get(&instance_id)
        .map_err(|e| e.to_string())?;
    let mgr = state.instance_manager.clone();
    let inst_id_c = inst.id.clone();
    let client_mods =
        tokio::task::spawn_blocking(move || collect_instance_shared_mods(&mgr, &inst_id_c))
            .await
            .map_err(|e| format!("Сбой сканирования модов сборки: {e}"))?
            .map_err(|e| e.to_string())?;

    Ok(compare_room_mods(
        &manifest,
        &inst.mc_version,
        &inst.loader,
        &client_mods,
    ))
}

async fn install_from_modrinth_hash_match(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    spec: &SharedModSpec,
    matched: &ModrinthHashMatch,
) -> Result<String, String> {
    let safe_name = sanitize_simple_jar_name(&matched.filename)
        .or_else(|| sanitize_simple_jar_name(&spec.filename))
        .ok_or_else(|| format!("Некорректное имя файла мода '{}'", matched.filename))?;

    let mods_dir = mgr
        .game_dir(instance_id)
        .map_err(|e| e.to_string())?
        .join(ContentKind::Mods.game_subdir());
    tokio::fs::create_dir_all(&mods_dir)
        .await
        .map_err(|e| e.to_string())?;
    let dest = mods_dir.join(&safe_name);

    http.download_file(
        &matched.download_url,
        &dest,
        Some(&ExpectedHash::sha1(&matched.sha1)),
        None,
    )
    .await
    .map_err(|e| e.to_string())?;

    let mgr_c = mgr.clone();
    let inst_c = instance_id.to_string();
    let meta = InstalledModMeta {
        filename: safe_name.clone(),
        name: if spec.title.trim().is_empty() {
            safe_name.clone()
        } else {
            spec.title.clone()
        },
        source: ModSource::Modrinth,
        project_id: Some(matched.project_id.clone()),
        slug: None,
        version_id: Some(matched.version_id.clone()),
        version_number: Some(matched.version_number.clone()),
        icon_url: None,
        incompatible_ids: Vec::new(),
        installed_by_optimizer: false,
    };
    tokio::task::spawn_blocking(move || koster_core::mods::local::record_installed_mod(&mgr_c, &inst_c, meta))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    Ok(safe_name)
}

fn sanitize_simple_jar_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return None;
    }
    Some(trimmed.to_string())
}

#[tauri::command]
pub async fn p2p_install_missing_mods_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    instance_id: String,
    mods: Vec<SharedModSpec>,
) -> Result<P2pModSyncInstallResult, String> {
    let inst = state
        .instance_manager
        .get(&instance_id)
        .map_err(|e| e.to_string())?;
    let http = state.http_client().await;
    let config = state.config.read().await.clone();
    let cf_key = resolve_curseforge_api_key(&config);

    // Pre-resolve all non-empty SHA-1 hashes against Modrinth in a single batch call
    let all_hashes: Vec<String> = mods
        .iter()
        .map(|m| m.sha1.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    let sha1_matches: HashMap<String, ModrinthHashMatch> = if all_hashes.is_empty() {
        HashMap::new()
    } else {
        lookup_modrinth_files_by_sha1(&http, &all_hashes)
            .await
            .unwrap_or_default()
    };

    let mut result = P2pModSyncInstallResult {
        installed: Vec::new(),
        skipped: Vec::new(),
        failed: Vec::new(),
        restricted: Vec::new(),
    };

    let total = mods.len();
    for (idx, spec) in mods.into_iter().enumerate() {
        let mod_label = if spec.title.trim().is_empty() {
            spec.filename.clone()
        } else {
            spec.title.clone()
        };
        let _ = app.emit(
            "koster://p2p-sync-progress",
            P2pSyncProgressEvent {
                current: idx + 1,
                total,
                mod_name: mod_label.clone(),
            },
        );

        let sha_key = spec.sha1.trim().to_ascii_lowercase();

        match spec.source {
            Some(ModSource::Modrinth) => {
                let mut done = false;
                if let Some(ver_id) = spec.version_id.as_deref().filter(|s| !s.trim().is_empty()) {
                    match install_modrinth_specific_version(
                        &http,
                        &state.instance_manager,
                        &inst.id,
                        ver_id,
                        Some(&mod_label),
                        None,
                        None,
                        None,
                        &inst.mc_version,
                        &inst.loader,
                        ContentKind::Mods,
                        false,
                        None,
                        None,
                    )
                    .await
                    {
                        Ok(out) => {
                            if out.installed_files.is_empty() {
                                result.skipped.push(mod_label.clone());
                            } else {
                                result.installed.push(mod_label.clone());
                            }
                            done = true;
                        }
                        Err(err) => {
                            warn!(
                                mod_name = %mod_label,
                                error = %err,
                                "Specific Modrinth version install failed; trying project lookup"
                            );
                        }
                    }
                }

                if !done
                    && let Some(pid) = spec.project_id.as_deref().filter(|s| !s.trim().is_empty())
                {
                    match install_modrinth_project(
                        &http,
                        &state.instance_manager,
                        &inst.id,
                        pid,
                        Some(&mod_label),
                        None,
                        &inst.mc_version,
                        &inst.loader,
                        ContentKind::Mods,
                        false,
                        None,
                        None,
                    )
                    .await
                    {
                        Ok(out) => {
                            if out.installed_files.is_empty() {
                                result.skipped.push(mod_label.clone());
                            } else {
                                result.installed.push(mod_label.clone());
                            }
                            done = true;
                        }
                        Err(err) => {
                            warn!(
                                mod_name = %mod_label,
                                error = %err,
                                "Modrinth project install failed"
                            );
                        }
                    }
                }

                if !done {
                    if let Some(matched) = sha1_matches.get(&sha_key) {
                        match install_from_modrinth_hash_match(
                            &http,
                            &state.instance_manager,
                            &inst.id,
                            &spec,
                            matched,
                        )
                        .await
                        {
                            Ok(_) => result.installed.push(mod_label),
                            Err(_) => result.failed.push(mod_label),
                        }
                    } else {
                        result.failed.push(mod_label);
                    }
                }
            }
            Some(ModSource::CurseForge) => {
                let parsed_id = spec
                    .project_id
                    .as_deref()
                    .and_then(|s| s.trim().parse::<u64>().ok());

                if let (Some(api_key), Some(mod_id)) = (cf_key.as_deref(), parsed_id) {
                    let cf_url = format!("https://www.curseforge.com/projects/{mod_id}");
                    match install_curseforge_content(
                        &http,
                        api_key,
                        &state.instance_manager,
                        &inst.id,
                        mod_id,
                        &mod_label,
                        None,
                        &cf_url,
                        &inst.mc_version,
                        &inst.loader,
                        ContentKind::Mods,
                        None,
                        None,
                    )
                    .await
                    {
                        Ok(out) => {
                            if out.installed_files.is_empty() {
                                result.skipped.push(mod_label);
                            } else {
                                result.installed.push(mod_label);
                            }
                        }
                        Err(KosterError::ModDistributionRestricted {
                            mod_name,
                            website_url,
                        }) => {
                            if let Some(matched) = sha1_matches.get(&sha_key) {
                                match install_from_modrinth_hash_match(
                                    &http,
                                    &state.instance_manager,
                                    &inst.id,
                                    &spec,
                                    matched,
                                )
                                .await
                                {
                                    Ok(_) => result.installed.push(mod_label),
                                    Err(_) => result.restricted.push(ManualDownloadItem {
                                        mod_name,
                                        file_name: spec.filename,
                                        target_subdir: ContentKind::Mods.game_subdir().to_string(),
                                        expected_sha1: (!sha_key.is_empty()).then_some(sha_key),
                                        website_url,
                                        source_project_id: Some(mod_id.to_string()),
                                        source_file_id: spec.version_id,
                                    }),
                                }
                            } else {
                                result.restricted.push(ManualDownloadItem {
                                    mod_name,
                                    file_name: spec.filename,
                                    target_subdir: ContentKind::Mods.game_subdir().to_string(),
                                    expected_sha1: (!sha_key.is_empty()).then_some(sha_key),
                                    website_url,
                                    source_project_id: Some(mod_id.to_string()),
                                    source_file_id: spec.version_id,
                                });
                            }
                        }
                        Err(_) => {
                            if let Some(matched) = sha1_matches.get(&sha_key) {
                                match install_from_modrinth_hash_match(
                                    &http,
                                    &state.instance_manager,
                                    &inst.id,
                                    &spec,
                                    matched,
                                )
                                .await
                                {
                                    Ok(_) => result.installed.push(mod_label),
                                    Err(_) => result.failed.push(mod_label),
                                }
                            } else {
                                result.failed.push(mod_label);
                            }
                        }
                    }
                } else if let Some(matched) = sha1_matches.get(&sha_key) {
                    match install_from_modrinth_hash_match(
                        &http,
                        &state.instance_manager,
                        &inst.id,
                        &spec,
                        matched,
                    )
                    .await
                    {
                        Ok(_) => result.installed.push(mod_label),
                        Err(_) => result.failed.push(mod_label),
                    }
                } else if let Some(mod_id) = parsed_id {
                    result.restricted.push(ManualDownloadItem {
                        mod_name: mod_label,
                        file_name: spec.filename,
                        target_subdir: ContentKind::Mods.game_subdir().to_string(),
                        expected_sha1: (!sha_key.is_empty()).then_some(sha_key),
                        website_url: format!("https://www.curseforge.com/projects/{mod_id}"),
                        source_project_id: Some(mod_id.to_string()),
                        source_file_id: spec.version_id,
                    });
                } else {
                    result.failed.push(mod_label);
                }
            }
            Some(ModSource::Local) | None => {
                if let Some(matched) = sha1_matches.get(&sha_key) {
                    match install_from_modrinth_hash_match(
                        &http,
                        &state.instance_manager,
                        &inst.id,
                        &spec,
                        matched,
                    )
                    .await
                    {
                        Ok(_) => result.installed.push(mod_label),
                        Err(_) => result.failed.push(mod_label),
                    }
                } else {
                    result.failed.push(mod_label);
                }
            }
        }
    }

    Ok(result)
}

// ---------------------------------------------------------------------------
// 8. Restricted Modpack Pickup & Native Self-Updater
// ---------------------------------------------------------------------------

const RELEASE_PAGE_URL: &str = "https://github.com/squuu-rar/koster/releases/latest";
const MAX_MODPACK_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ModpackRestrictedEvent {
    pub title: String,
    pub website_url: String,
    pub hint_name: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub update_available: bool,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub published_at: Option<String>,
    pub in_place_supported: bool,
    pub release_page_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateProgressEvent {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub phase: String,
}

fn is_in_place_update_supported() -> bool {
    cfg!(target_os = "windows")
        || cfg!(target_os = "macos")
        || (cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some())
}

#[tauri::command]
pub async fn find_downloaded_modpack_cmd(hint_name: String) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || find_downloaded_modpack_blocking(&hint_name))
        .await
        .map_err(|e| format!("Сбой фоновой задачи поиска модпака: {e}"))
}

fn find_downloaded_modpack_blocking(hint_name: &str) -> Option<String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(user_dirs) = directories::UserDirs::new() {
        if let Some(dl) = user_dirs.download_dir() {
            dirs.push(dl.to_path_buf());
        }
        let fallback = user_dirs.home_dir().join("Downloads");
        if !dirs.iter().any(|d| d == &fallback) {
            dirs.push(fallback);
        }
    }

    let hint_words: Vec<String> = hint_name
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.chars().count() >= 4)
        .collect();

    let now = std::time::SystemTime::now();
    let max_age = std::time::Duration::from_secs(30 * 60);
    let recent_fallback_age = std::time::Duration::from_secs(5 * 60);

    let mut best_hint_match: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut best_recent: Option<(std::time::SystemTime, PathBuf)> = None;

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_MODPACK_ARCHIVE_BYTES {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("zip") && !ext.eq_ignore_ascii_case("mrpack") {
                continue;
            }
            let Ok(mtime) = meta.modified() else {
                continue;
            };
            let Ok(age) = now.duration_since(mtime) else {
                continue;
            };
            if age > max_age {
                continue;
            }

            let file_lower = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            if !hint_words.is_empty() && hint_words.iter().any(|w| file_lower.contains(w)) {
                let replace = best_hint_match
                    .as_ref()
                    .is_none_or(|(prev_t, _)| mtime > *prev_t);
                if replace {
                    best_hint_match = Some((mtime, path.clone()));
                }
            }

            if age <= recent_fallback_age {
                let replace = best_recent
                    .as_ref()
                    .is_none_or(|(prev_t, _)| mtime > *prev_t);
                if replace {
                    best_recent = Some((mtime, path));
                }
            }
        }
    }

    best_hint_match
        .or(best_recent)
        .map(|(_, p)| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn check_app_update_cmd(app: AppHandle) -> Result<AppUpdateInfo, String> {
    use tauri_plugin_updater::UpdaterExt;

    let current_version = app.package_info().version.to_string();
    let in_place_supported = is_in_place_update_supported();
    let updater = app
        .updater()
        .map_err(|e| format!("Не удалось инициализировать модуль обновлений: {e}"))?;

    match updater.check().await {
        Ok(Some(update)) => Ok(AppUpdateInfo {
            current_version,
            update_available: true,
            latest_version: Some(update.version),
            notes: update.body.filter(|s| !s.trim().is_empty()),
            published_at: update.date.map(|d| d.to_string()),
            in_place_supported,
            release_page_url: RELEASE_PAGE_URL.to_string(),
        }),
        Ok(None) => Ok(AppUpdateInfo {
            current_version,
            update_available: false,
            latest_version: None,
            notes: None,
            published_at: None,
            in_place_supported,
            release_page_url: RELEASE_PAGE_URL.to_string(),
        }),
        Err(err) => Err(format!("Не удалось проверить обновления: {err}")),
    }
}

#[tauri::command]
pub async fn install_app_update_cmd(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;

    if !is_in_place_update_supported() {
        return Err(
            "Автоматическая установка поддерживается на Windows, macOS и в Linux AppImage. Скачайте новую версию на странице релиза GitHub."
                .to_string(),
        );
    }

    let updater = app
        .updater()
        .map_err(|e| format!("Не удалось инициализировать модуль обновлений: {e}"))?;

    let Some(update) = updater
        .check()
        .await
        .map_err(|e| format!("Не удалось проверить наличие обновления: {e}"))?
    else {
        return Err("Установлена последняя версия приложения.".to_string());
    };

    let app_chunk = app.clone();
    let app_finish = app.clone();
    let downloaded_total = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let downloaded_for_chunk = Arc::clone(&downloaded_total);
    let downloaded_for_finish = Arc::clone(&downloaded_total);

    update
        .download_and_install(
            move |chunk_len, content_len| {
                let total_so_far = downloaded_for_chunk
                    .fetch_add(chunk_len as u64, std::sync::atomic::Ordering::Relaxed)
                    .saturating_add(chunk_len as u64);
                let _ = app_chunk.emit(
                    "koster://app-update-progress",
                    AppUpdateProgressEvent {
                        downloaded_bytes: total_so_far,
                        total_bytes: content_len,
                        phase: "downloading".to_string(),
                    },
                );
            },
            move || {
                let final_bytes =
                    downloaded_for_finish.load(std::sync::atomic::Ordering::Relaxed);
                let _ = app_finish.emit(
                    "koster://app-update-progress",
                    AppUpdateProgressEvent {
                        downloaded_bytes: final_bytes,
                        total_bytes: Some(final_bytes),
                        phase: "installing".to_string(),
                    },
                );
            },
        )
        .await
        .map_err(|e| format!("Ошибка установки обновления: {e}"))?;

    // Restart cleanly after returning Ok(()) to the frontend IPC caller
    let app_restart = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        app_restart.restart();
    });

    Ok(())
}
