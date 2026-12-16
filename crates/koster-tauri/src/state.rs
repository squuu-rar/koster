use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use koster_core::{
    AccountStore, AppConfig, HardwareProfile, HttpClient, InstanceManager, KosterPaths,
    LaunchCancelToken, MirrorConfig, ProxyConfig,
};
use tokio::sync::{Mutex, RwLock};
use tracing::{error, warn};

/// Shared application state managed by Tauri across all IPC commands and custom protocol handlers.
pub struct AppState {
    pub paths: KosterPaths,
    pub instance_manager: InstanceManager,
    pub config: RwLock<AppConfig>,
    pub http: RwLock<Arc<HttpClient>>,
    pub accounts: RwLock<AccountStore>,
    pub hardware: RwLock<Option<HardwareProfile>>,
    pub launch_cancel: Mutex<Option<LaunchCancelToken>>,
    pub active_launch_instance_id: RwLock<Option<String>>,
    pub mod_install_cancels: Mutex<HashMap<String, LaunchCancelToken>>,
    pub modpack_cancel: Mutex<Option<LaunchCancelToken>>,
    pub microsoft_login_seq: AtomicU64,
    pub microsoft_login_cancel: Mutex<Option<(u64, LaunchCancelToken)>>,
    pub p2p_host: Mutex<Option<koster_p2p::HostSession>>,
    pub p2p_client: Mutex<Option<koster_p2p::ClientSession>>,
    pub detected_lan_port: RwLock<Option<u16>>,
}

impl AppState {
    pub fn initialize() -> Self {
        let paths = match KosterPaths::system() {
            Ok(p) => p,
            Err(err) => {
                error!(error = %err, "Failed to resolve system project directories; falling back to temp dir");
                KosterPaths::from_root(std::env::temp_dir().join("koster-launcher"))
            }
        };

        if let Err(err) = paths.ensure_base_dirs() {
            error!(error = %err, "Failed to create base Koster directories");
        }

        let config = match AppConfig::load(&paths) {
            Ok(c) => c,
            Err(err) => {
                warn!(error = %err, "Failed to load config.json; using defaults");
                AppConfig::default()
            }
        };

        let accounts = match AccountStore::load(&paths) {
            Ok(a) => a,
            Err(err) => {
                warn!(error = %err, "Failed to load accounts.json; using empty store");
                AccountStore::default()
            }
        };

        let http = Arc::new(build_http_client(&config));
        let instance_manager = InstanceManager::new(paths.clone());

        Self {
            paths,
            instance_manager,
            config: RwLock::new(config),
            http: RwLock::new(http),
            accounts: RwLock::new(accounts),
            hardware: RwLock::new(None),
            launch_cancel: Mutex::new(None),
            active_launch_instance_id: RwLock::new(None),
            mod_install_cancels: Mutex::new(HashMap::new()),
            modpack_cancel: Mutex::new(None),
            microsoft_login_seq: AtomicU64::new(0),
            microsoft_login_cancel: Mutex::new(None),
            p2p_host: Mutex::new(None),
            p2p_client: Mutex::new(None),
            detected_lan_port: RwLock::new(None),
        }
    }

    pub async fn http_client(&self) -> Arc<HttpClient> {
        Arc::clone(&*self.http.read().await)
    }

    pub async fn rebuild_http(&self, config: &AppConfig) {
        let client = Arc::new(build_http_client(config));
        *self.http.write().await = client;
    }
}

pub fn build_http_client(config: &AppConfig) -> HttpClient {
    match HttpClient::new(&config.proxy, &config.mirrors) {
        Ok(client) => client,
        Err(err) => {
            warn!(error = %err, "Failed to build HttpClient with configured proxy/mirrors; falling back to direct client");
            HttpClient::new(&ProxyConfig::None, &MirrorConfig::default())
                .unwrap_or_else(|_| HttpClient::direct_fallback())
        }
    }
}
