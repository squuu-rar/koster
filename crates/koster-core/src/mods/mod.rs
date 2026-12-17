pub mod conflicts;
pub mod curseforge;
pub mod html_to_md;
pub mod local;
pub mod media;
pub mod modpacks;
pub mod modrinth;
pub mod presets;
pub mod translate;
pub mod types;

pub use conflicts::{
    ConflictSeverity, ModConflict, analyze_installed_conflicts, canonical_mod_keys_for_entry,
    canonical_mod_keys_from_parts, check_candidate_conflicts,
};
pub use curseforge::{
    CfFileInfo, CfModSummary, check_curseforge_updates, curseforge_file_page_url,
    curseforge_files_list_url, fetch_curseforge_file_changelog, fetch_curseforge_files_batch,
    fetch_curseforge_mods_batch,
    fetch_curseforge_project_details, fetch_curseforge_project_versions,
    install_curseforge_content, install_curseforge_mod, install_curseforge_specific_file,
    loader_to_curseforge_type, resolve_curseforge_api_key, search_curseforge,
};
pub use html_to_md::html_to_markdown;
pub use local::{
    index_untracked_content, list_installed_content, list_installed_mods, record_installed_content,
    record_installed_content_batch, record_installed_mod, remove_content,
    remove_existing_project_files, remove_mod, remove_mods_by_filenames, toggle_content,
    toggle_mod,
};
pub use media::{
    MAX_GALLERY_IMAGE_BYTES, MAX_ICON_BYTES, fetch_cached_image_bytes,
    read_cached_image_if_present, refresh_cached_image_bytes,
};
pub use modpacks::{
    ManualDownloadItem, ManualPickupResult, ModpackFormat, ModpackInstallEvent,
    ModpackInstallOutcome, ModpackPreview, attach_modpack_icon_from_archive,
    attach_modpack_icon_from_url, default_download_dirs, extract_modpack_archive_icon,
    find_and_attach_modpack_cover_by_name, infer_image_ext, inspect_modpack_archive,
    install_curseforge_pack_from_file, install_modpack_from_catalog, install_mrpack_from_file,
    parse_modrinth_cdn_url, scan_and_pickup_manual_downloads,
};
pub use modrinth::{
    ModrinthHashMatch, ModrinthProjectBrief, check_modrinth_updates,
    fetch_modrinth_compatible_version, fetch_modrinth_project_details,
    fetch_modrinth_project_versions, fetch_modrinth_projects_batch, install_modrinth_project,
    install_modrinth_specific_version, loader_to_modrinth, lookup_modrinth_files_by_sha1,
    search_modrinth,
};
pub use presets::{
    OptimizationModSpec, OptimizationModsReport, detect_conflicting_renderer,
    install_3d_skin_layers_mod, install_optimization_mods, install_skins_mod_preset,
    select_optimization_mod_slugs,
};
pub use translate::{
    is_predominantly_cyrillic, translate_markdown_to_ru, translate_text_to_ru,
};
pub use types::{
    CatalogCategory, CatalogSort, ContentKind, DependencyKind, InstallModOutcome,
    InstalledModEntry, InstalledModMeta, ModDependencyInfo, ModSearchHit, ModSearchPage, ModSource,
    ModUpdateCandidate, ProjectDetails, ProjectGalleryImage, ProjectLinks, ProjectVersionItem,
    SideSupport, VersionChannel,
};
