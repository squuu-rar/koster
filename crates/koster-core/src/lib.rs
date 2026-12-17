pub mod accounts;
pub mod config;
pub mod elyby;
pub mod error;
pub mod fs_util;
pub mod hardware;
pub mod import;
pub mod instances;
pub mod java;
pub mod microsoft;
pub mod minecraft;
pub mod mods;
pub mod net;
pub mod optimizer;
pub mod paths;
pub mod skins;

pub use accounts::{
    Account, AccountKind, AccountStore, SkinModel, offline_minecraft_uuid, validate_username,
};
pub use config::{
    AppConfig, BackgroundConfig, MAX_BACKGROUND_BYTES, MirrorConfig, ProxyConfig,
    clear_global_background, global_background_path, set_global_background,
};
pub use error::{KosterError, Result};
pub use fs_util::{
    filter_xdg_data_dirs_for_appdir, strip_appimage_env_from_std, strip_appimage_env_from_tokio,
};
pub use hardware::{GpuInfo, GpuKind, GpuVendor, HardwareProfile, detect_hardware};
pub use import::{
    ExternalDiscovery, ExternalLauncherKind, ExternalProfile, ExternalSearchRoots, ExternalWorld,
    ImportOptions, InstanceWorldEntry, delete_instance_world, discover_external_launchers,
    discover_in_roots, import_external_profile, import_world_from_folder, import_world_from_zip,
    inspect_custom_minecraft_folder, list_instance_worlds,
};
pub use instances::{
    InstanceConfig, InstanceManager, MAX_INSTANCE_BACKGROUND_BYTES, MAX_INSTANCE_ICON_BYTES,
    ModLoader, slugify_instance_id, validate_instance_id,
};
pub use java::{JavaRuntime, discover_local_javas, ensure_java_runtime, parse_java_major_version};
pub use microsoft::{
    MicrosoftAuthResult, MicrosoftDeviceCode, MicrosoftEndpoints, exchange_msa_for_minecraft,
    poll_device_code_and_authenticate, refresh_microsoft_account, resolve_microsoft_client_id,
    start_device_code_flow,
};
pub use minecraft::{
    FabricLoaderEntry, ForgeLikeKind, LaunchCancelToken, LaunchEvent, LaunchRequest,
    LoaderProfileOverlay, VersionEntry, VersionManifest, detect_system_openal_linux,
    fetch_fabric_loaders, fetch_forge_versions, fetch_neoforge_versions, fetch_version_manifest,
    run_launch_pipeline,
};
pub use mods::{
    CatalogCategory, CatalogSort, CfFileInfo, CfModSummary, ConflictSeverity, ContentKind,
    DependencyKind, InstallModOutcome, InstalledModEntry, InstalledModMeta,
    MAX_GALLERY_IMAGE_BYTES, MAX_ICON_BYTES, ManualDownloadItem, ManualPickupResult, ModConflict,
    ModDependencyInfo, ModSearchHit, ModSearchPage, ModSource, ModUpdateCandidate, ModpackFormat,
    ModpackInstallEvent, ModpackInstallOutcome, ModpackPreview, ModrinthHashMatch,
    ModrinthProjectBrief, OptimizationModSpec, OptimizationModsReport, ProjectDetails,
    ProjectGalleryImage, ProjectLinks, ProjectVersionItem, SideSupport, VersionChannel,
    analyze_installed_conflicts, attach_modpack_icon_from_archive, attach_modpack_icon_from_url,
    canonical_mod_keys_for_entry, canonical_mod_keys_from_parts, check_candidate_conflicts,
    check_curseforge_updates, check_modrinth_updates, curseforge_file_page_url,
    curseforge_files_list_url, default_download_dirs, detect_conflicting_renderer, extract_modpack_archive_icon,
    fetch_cached_image_bytes, fetch_curseforge_file_changelog, fetch_curseforge_files_batch,
    fetch_curseforge_mods_batch, fetch_curseforge_project_details,
    fetch_curseforge_project_versions, fetch_modrinth_project_details,
    fetch_modrinth_project_versions, fetch_modrinth_projects_batch,
    find_and_attach_modpack_cover_by_name, html_to_markdown, index_untracked_content,
    infer_image_ext, inspect_modpack_archive, install_curseforge_content, install_curseforge_mod,
    install_curseforge_pack_from_file, install_curseforge_specific_file,
    install_modpack_from_catalog, install_modrinth_project, install_modrinth_specific_version,
    install_mrpack_from_file, install_3d_skin_layers_mod, install_optimization_mods,
    install_skins_mod_preset,
    is_predominantly_cyrillic, list_installed_content, list_installed_mods,
    lookup_modrinth_files_by_sha1, parse_modrinth_cdn_url, read_cached_image_if_present,
    record_installed_content_batch, refresh_cached_image_bytes, remove_content,
    remove_existing_project_files, remove_mod, resolve_curseforge_api_key,
    scan_and_pickup_manual_downloads, search_curseforge, search_modrinth,
    select_optimization_mod_slugs, toggle_content, toggle_mod, translate_markdown_to_ru,
    translate_text_to_ru,
};
pub use net::{
    DownloadProgress, ExpectedHash, HashAlgorithm, HttpClient, ProgressCallback, assert_file_hash,
    compute_file_hash, percent_encode, verify_file_hash,
};
pub use optimizer::{
    OptimizationBackup, OptimizationPlan, PerformanceTier, apply_optimization_to_instance,
    build_optimization_plan, build_optimization_plan_with_mods, classify_hardware,
    estimate_java_major_for_mc, has_optimization_backup, load_optimization_backup,
    recommend_ram_mb, recommend_ram_mb_for_mods, record_optimization_mods_report,
    record_optimizer_installed_mods, revert_optimization_for_instance,
};
pub use paths::KosterPaths;
pub use skins::{
    AppliedSkinMode, KOSTER_SKIN_PACK_FILENAME, LibrarySkinEntry, MAX_SKIN_BYTES,
    account_skin_path, clear_account_skin, delete_library_skin, find_recent_downloaded_skin_png,
    has_3d_skin_layers, has_custom_skin_loader, is_safe_skin_filename, library_skin_path,
    list_library_skins, matching_library_skin_for_account, parse_png_dimensions,
    save_skin_bytes_to_library, select_account_skin_from_library, set_account_skin_from_bytes,
    set_account_skin_from_file, set_account_skin_model, sync_local_skin_for_launch,
    validate_minecraft_skin_png,
};
