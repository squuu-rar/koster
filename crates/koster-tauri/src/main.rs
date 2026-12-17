#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod protocol;
mod state;

use tauri::Manager;
use tracing::error;
use tracing_subscriber::EnvFilter;

use crate::state::AppState;

fn main() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("koster_core=info,koster_tauri=info,warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let app_state = AppState::initialize();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            if let (Some(win), Some(icon)) = (
                app.get_webview_window("main"),
                app.default_window_icon().cloned(),
            ) {
                let _ = win.set_icon(icon);
            }
            Ok(())
        })
        .manage(app_state)
        .register_uri_scheme_protocol("koster", protocol::handle_koster_protocol)
        .invoke_handler(tauri::generate_handler![
            // Bootstrap, Config & Backgrounds
            commands::get_bootstrap_state,
            commands::detect_hardware_cmd,
            commands::save_config_cmd,
            commands::update_background_settings_cmd,
            commands::set_global_background_cmd,
            commands::clear_global_background_cmd,
            // Instances, Icons, Backgrounds, Launch & Optimization
            commands::list_instances_summary,
            commands::create_instance_cmd,
            commands::update_instance_cmd,
            commands::duplicate_instance_cmd,
            commands::delete_instance_cmd,
            commands::switch_instance_to_fabric_cmd,
            commands::set_instance_icon_cmd,
            commands::clear_instance_icon_cmd,
            commands::auto_fetch_instance_icon_cmd,
            commands::set_instance_background_cmd,
            commands::clear_instance_background_cmd,
            commands::select_instance_cmd,
            commands::open_instance_folder_cmd,
            commands::open_world_folder_cmd,
            commands::fetch_mc_versions_cmd,
            commands::fetch_loader_versions_cmd,
            commands::launch_instance_cmd,
            commands::stop_launch_cmd,
            commands::get_optimization_preview_cmd,
            commands::optimize_instance_cmd,
            commands::revert_optimization_cmd,
            // Instance Content, Conflicts, Updates & Worlds
            commands::list_instance_content_cmd,
            commands::index_untracked_content_cmd,
            commands::check_candidate_conflicts_cmd,
            commands::toggle_content_cmd,
            commands::remove_content_cmd,
            commands::install_skins_preset_cmd,
            commands::check_content_updates_cmd,
            commands::apply_content_update_cmd,
            commands::list_instance_worlds_cmd,
            commands::delete_instance_world_cmd,
            commands::import_world_zip_cmd,
            commands::import_world_folder_cmd,
            // Catalog, Project Details, Image Cache, Translation, Modpacks & Pickup
            commands::search_catalog_cmd,
            commands::fetch_project_details_cmd,
            commands::fetch_project_versions_cmd,
            commands::fetch_cf_changelog_cmd,
            commands::prefetch_images_cmd,
            commands::translate_summaries_cmd,
            commands::translate_markdown_cmd,
            commands::install_catalog_item_cmd,
            commands::install_specific_version_cmd,
            commands::cancel_mod_install_cmd,
            commands::inspect_local_modpack_cmd,
            commands::install_catalog_modpack_cmd,
            commands::install_local_modpack_cmd,
            commands::cancel_modpack_install_cmd,
            commands::pickup_manual_downloads_cmd,
            commands::find_downloaded_modpack_cmd,
            // Accounts & Skins
            commands::list_accounts_cmd,
            commands::add_offline_account_cmd,
            commands::login_elyby_cmd,
            commands::start_microsoft_login_cmd,
            commands::complete_microsoft_login_cmd,
            commands::cancel_microsoft_login_cmd,
            commands::select_active_account_cmd,
            commands::delete_account_cmd,
            commands::fetch_elyby_skin_url_cmd,
            commands::resolve_account_skin_cmd,
            commands::list_skin_library_cmd,
            commands::upload_account_skin_cmd,
            commands::select_library_skin_cmd,
            commands::set_account_skin_model_cmd,
            commands::clear_account_skin_cmd,
            commands::delete_library_skin_cmd,
            commands::lookup_elyby_skin_cmd,
            commands::import_elyby_skin_cmd,
            commands::save_account_remote_skin_to_library_cmd,
            commands::pickup_downloaded_skin_cmd,
            commands::check_instance_has_csl_cmd,
            commands::check_instance_has_3d_skins_cmd,
            commands::install_3d_skins_mod_cmd,
            // External Launcher Importer
            commands::discover_external_launchers_cmd,
            commands::inspect_custom_folder_cmd,
            commands::import_external_profile_cmd,
            // P2P Multiplayer with Friends
            commands::p2p_get_state_cmd,
            commands::p2p_start_host_cmd,
            commands::p2p_set_host_lan_port_cmd,
            commands::p2p_stop_host_cmd,
            commands::p2p_connect_client_cmd,
            commands::p2p_disconnect_client_cmd,
            commands::p2p_compare_mods_cmd,
            commands::p2p_install_missing_mods_cmd,
            // Native App Self-Updater
            commands::check_app_update_cmd,
            commands::install_app_update_cmd,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        error!(error = %err, "Error while running Koster 2.0 Tauri application");
    }
}
