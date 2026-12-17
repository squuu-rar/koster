pub mod fabric;
pub mod forge_like;
pub mod launch;
pub mod manifest;
pub mod rules;

pub use fabric::{
    FabricLoaderEntry, FabricLoaderInfo, FabricProfile, LoaderProfileOverlay, MavenCoordinate,
    ResolvedLibrary, fetch_fabric_loaders, fetch_fabric_profile, find_cached_fabric_profile,
    merge_libraries, merge_version_with_fabric, merge_version_with_overlay,
};
pub use forge_like::{
    ForgeLikeKind, fetch_forge_versions, fetch_neoforge_versions, forge_installer_url,
    install_forge_like, neoforge_installer_url, neoforge_prefix_for_mc, normalize_forge_version,
    pick_recommended_neoforge_version, read_jar_main_class,
};
pub use launch::{
    BuildCommandParams, LaunchCancelToken, LaunchCommandSpec, LaunchEvent, LaunchRequest,
    build_launch_command, detect_system_openal_linux, run_launch_pipeline,
};
pub use manifest::{
    ArgumentEntry, AssetIndex, AssetIndexRef, AssetObject, VersionDetails, VersionEntry,
    VersionManifest, fetch_asset_index, fetch_version_details, fetch_version_manifest,
};
pub use rules::{ArchKind, LaunchFeatures, OsKind, OsRule, Platform, Rule, evaluate_rules};
