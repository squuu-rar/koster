use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Semaphore, mpsc, watch};
use tracing::{debug, info, warn};

use crate::accounts::{Account, AccountKind, AccountStore};
use crate::config::AppConfig;
use crate::elyby;
use crate::error::{KosterError, Result};
use crate::fs_util::{extract_zip_safe, strip_appimage_env_from_tokio};
#[cfg(unix)]
use crate::fs_util::strip_appimage_env_from_std;
use crate::hardware::{GpuKind, GpuVendor, HardwareProfile, detect_hardware};
use crate::instances::{InstanceConfig, InstanceManager, ModLoader};
use crate::java;
use crate::microsoft;
use crate::minecraft::fabric::{MergedVersion, fetch_fabric_profile, merge_version_with_overlay};
use crate::minecraft::forge_like::{ForgeLikeKind, install_forge_like};
use crate::minecraft::manifest::{ArgumentEntry, fetch_asset_index, fetch_version_details};
use crate::minecraft::rules::{LaunchFeatures, OsKind, Platform, evaluate_rules};
use crate::net::{DownloadProgress, ExpectedHash, HttpClient, ProgressCallback};
use crate::paths::KosterPaths;
use crate::skins::{AppliedSkinMode, sync_local_skin_for_launch};

const LAUNCHER_NAME: &str = "Koster";
const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Subdirectories under `${natives_directory}` expected by Minecraft 26.4+.
const NATIVES_SUBDIRS: [&str; 4] = ["java", "jna", "lwjgl", "netty"];

/// Real-time status events emitted while preparing and running Minecraft.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LaunchEvent {
    Stage {
        label: String,
        current: u64,
        total: u64,
    },
    GameStarted {
        pid: u32,
    },
    LogLine {
        is_stderr: bool,
        line: String,
    },
    GameExited {
        exit_code: Option<i32>,
    },
    Failed {
        error: String,
    },
}

/// Cooperative cancellation token allowing the caller/UI to abort downloads or terminate Minecraft.
#[derive(Debug, Clone)]
pub struct LaunchCancelToken {
    tx: Arc<watch::Sender<bool>>,
}

impl LaunchCancelToken {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        Self { tx: Arc::new(tx) }
    }

    /// Signals cancellation (stops downloads or kills the running game process).
    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }

    /// Returns `true` once [`Self::cancel`] has been called.
    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.tx.subscribe()
    }
}

impl Default for LaunchCancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// All inputs required to prepare and launch a Minecraft instance.
#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub paths: KosterPaths,
    pub config: AppConfig,
    pub instance: InstanceConfig,
    pub account: Account,
    pub hardware: Option<HardwareProfile>,
}

/// Fully constructed command specification ready for `Command::new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub env_vars: Vec<(String, String)>,
}

/// Pure inputs for [`build_launch_command`].
pub struct BuildCommandParams<'a> {
    pub java_binary: &'a Path,
    pub merged: &'a MergedVersion,
    pub instance: &'a InstanceConfig,
    pub config: &'a AppConfig,
    pub account: &'a Account,
    pub paths: &'a KosterPaths,
    pub game_dir: &'a Path,
    pub natives_dir: &'a Path,
    pub client_jar: &'a Path,
    pub authlib_injector: Option<&'a Path>,
    pub platform: Platform,
    pub features: &'a LaunchFeatures,
    pub hardware: Option<&'a HardwareProfile>,
    pub system_openal_path: Option<&'a Path>,
}

/// Detects a host-installed `libopenal.so.1` on Linux so older LWJGL 3.2.x versions
/// (MC 1.13–1.18.2) work reliably on PipeWire instead of failing with the bundled 2018 binary.
pub fn detect_system_openal_linux() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        #[cfg(target_arch = "aarch64")]
        const CANDIDATES: [&str; 3] = [
            "/usr/lib/libopenal.so.1",
            "/usr/lib/aarch64-linux-gnu/libopenal.so.1",
            "/usr/lib64/libopenal.so.1",
        ];
        #[cfg(not(target_arch = "aarch64"))]
        const CANDIDATES: [&str; 3] = [
            "/usr/lib/libopenal.so.1",
            "/usr/lib/x86_64-linux-gnu/libopenal.so.1",
            "/usr/lib64/libopenal.so.1",
        ];
        for path in CANDIDATES {
            let p = PathBuf::from(path);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn expand_placeholders(input: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = input.to_string();
    for (key, value) in vars {
        let needle = format!("${{{key}}}");
        if out.contains(&needle) {
            out = out.replace(&needle, value);
        }
    }
    out
}

fn expand_argument_entries(
    entries: &[ArgumentEntry],
    platform: Platform,
    features: &LaunchFeatures,
    vars: &HashMap<&str, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            ArgumentEntry::Simple(raw) => {
                out.push(expand_placeholders(raw, vars));
            }
            ArgumentEntry::Conditional { rules, value } => {
                if evaluate_rules(rules, platform, features) {
                    for raw in value.as_slice_vec() {
                        out.push(expand_placeholders(raw, vars));
                    }
                }
            }
        }
    }
    out
}

/// Ensures `-DignoreList=...` (used by Forge/NeoForge BootstrapLauncher) includes `client_jar`
/// filename without duplicating it, avoiding `LayerInstantiationException`.
fn ensure_client_in_ignore_list(jvm_args: &mut [String], client_jar: &Path) {
    let Some(client_name) = client_jar.file_name().and_then(|n| n.to_str()) else {
        return;
    };

    for arg in jvm_args.iter_mut() {
        if let Some(existing) = arg.strip_prefix("-DignoreList=") {
            let already_listed = existing
                .split(',')
                .any(|item| item.trim() == client_name);
            if !already_listed {
                if existing.trim().is_empty() {
                    *arg = format!("-DignoreList={client_name}");
                } else {
                    *arg = format!("-DignoreList={existing},{client_name}");
                }
            }
        }
    }
}

/// Computes Linux PRIME discrete GPU environment variables when requested.
fn compute_discrete_gpu_env(
    platform: Platform,
    prefer_discrete_gpu: bool,
    hardware: Option<&HardwareProfile>,
) -> Vec<(String, String)> {
    if platform.os != OsKind::Linux || !prefer_discrete_gpu {
        return Vec::new();
    }

    let Some(hw) = hardware else {
        return Vec::new();
    };

    let discrete_gpu = hw.gpus.iter().find(|g| g.kind == GpuKind::Discrete);
    match discrete_gpu.map(|g| g.vendor) {
        Some(GpuVendor::Nvidia) => vec![
            ("__NV_PRIME_RENDER_OFFLOAD".to_string(), "1".to_string()),
            (
                "__GLX_VENDOR_LIBRARY_NAME".to_string(),
                "nvidia".to_string(),
            ),
        ],
        Some(GpuVendor::Amd) if hw.has_hybrid_graphics => {
            vec![("DRI_PRIME".to_string(), "1".to_string())]
        }
        _ => Vec::new(),
    }
}

/// Constructs the complete JVM + Minecraft launch command (pure & deterministic for testing).
pub fn build_launch_command(params: &BuildCommandParams<'_>) -> Result<LaunchCommandSpec> {
    let effective_ram = params
        .instance
        .memory_mb
        .unwrap_or(params.config.default_memory_mb);
    let xms_mb = effective_ram.min(512);

    // Build classpath: all non-native libraries + client JAR
    let libs_root = params.paths.libraries_dir();
    let sep = params.platform.os.classpath_separator();
    let mut cp_entries: Vec<String> = params
        .merged
        .libraries
        .iter()
        .filter(|lib| !lib.is_native)
        .map(|lib| {
            let mut full = libs_root.clone();
            for segment in lib.relative_path.split('/') {
                if !segment.is_empty() {
                    full.push(segment);
                }
            }
            full.to_string_lossy().into_owned()
        })
        .collect();
    cp_entries.push(params.client_jar.to_string_lossy().into_owned());
    let classpath = cp_entries.join(sep);

    let (access_token, user_type, client_id) = match &params.account.kind {
        AccountKind::Offline => ("0".to_string(), "legacy".to_string(), String::new()),
        AccountKind::ElyBy {
            access_token,
            client_token,
        } => {
            let token = access_token
                .clone()
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| {
                    KosterError::AuthError(
                        "Ely.by account is missing an access token; sign in again".to_string(),
                    )
                })?;
            (token, "mojang".to_string(), client_token.clone())
        }
        AccountKind::Microsoft {
            mc_access_token, ..
        } => {
            let token = mc_access_token.trim().to_string();
            if token.is_empty() {
                return Err(KosterError::AuthError(
                    "Лицензионный аккаунт Microsoft не содержит токен Minecraft; войдите повторно."
                        .to_string(),
                ));
            }
            (token, "msa".to_string(), String::new())
        }
    };

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert(
        "natives_directory",
        params.natives_dir.to_string_lossy().into_owned(),
    );
    vars.insert("launcher_name", LAUNCHER_NAME.to_string());
    vars.insert("launcher_version", LAUNCHER_VERSION.to_string());
    vars.insert("classpath", classpath.clone());
    vars.insert("classpath_separator", sep.to_string());
    vars.insert(
        "library_directory",
        libs_root.to_string_lossy().into_owned(),
    );
    vars.insert("auth_player_name", params.account.username.clone());
    vars.insert("version_name", params.merged.version_name.clone());
    vars.insert(
        "game_directory",
        params.game_dir.to_string_lossy().into_owned(),
    );
    vars.insert(
        "assets_root",
        params.paths.assets_dir().to_string_lossy().into_owned(),
    );
    vars.insert("assets_index_name", params.merged.assets_name.clone());
    vars.insert("auth_uuid", params.account.mc_uuid.simple().to_string());
    vars.insert("auth_access_token", access_token);
    vars.insert("clientid", client_id);
    vars.insert("auth_xuid", String::new());
    vars.insert("user_type", user_type);
    vars.insert("version_type", params.merged.version_type.clone());
    vars.insert("user_properties", "{}".to_string());

    let mut args = Vec::new();
    args.push(format!("-Xms{xms_mb}M"));
    args.push(format!("-Xmx{effective_ram}M"));

    for custom_arg in &params.instance.jvm_args {
        let trimmed = custom_arg.trim();
        if !trimmed.is_empty() {
            args.push(expand_placeholders(trimmed, &vars));
        }
    }

    // authlib-injector must appear BEFORE `-cp` on the JVM command line (never for official Microsoft)
    if !matches!(params.account.kind, AccountKind::Microsoft { .. })
        && let Some(injector_jar) = params.authlib_injector
    {
        args.push(format!("-javaagent:{}=ely.by", injector_jar.display()));
    }

    let has_lwjgl_openal = classpath.to_ascii_lowercase().contains("lwjgl-openal");

    if !params.merged.jvm_arguments.is_empty() {
        let mut manifest_jvm = expand_argument_entries(
            &params.merged.jvm_arguments,
            params.platform,
            params.features,
            &vars,
        );
        ensure_client_in_ignore_list(&mut manifest_jvm, params.client_jar);

        let user_or_manifest_set_openal = args
            .iter()
            .chain(manifest_jvm.iter())
            .any(|a| a.starts_with("-Dorg.lwjgl.openal.libname="));
        if params.platform.os == OsKind::Linux
            && has_lwjgl_openal
            && !user_or_manifest_set_openal
            && let Some(openal_path) = params.system_openal_path
        {
            args.push(format!(
                "-Dorg.lwjgl.openal.libname={}",
                openal_path.display()
            ));
        }

        let has_lib_path = manifest_jvm
            .iter()
            .any(|a| a.starts_with("-Djava.library.path="));
        let has_cp = manifest_jvm
            .iter()
            .any(|a| a == "-cp" || a == "-classpath");
        if !has_lib_path {
            args.push(format!(
                "-Djava.library.path={}",
                params.natives_dir.display()
            ));
            if params.platform.os == OsKind::Osx {
                args.push("-XstartOnFirstThread".to_string());
            }
        }
        args.extend(manifest_jvm);
        if !has_cp {
            args.push("-cp".to_string());
            args.push(classpath);
        }
    } else {
        // Legacy format (e.g. Minecraft 1.12.2) lacks `arguments.jvm`
        let user_set_openal = args
            .iter()
            .any(|a| a.starts_with("-Dorg.lwjgl.openal.libname="));
        if params.platform.os == OsKind::Linux
            && has_lwjgl_openal
            && !user_set_openal
            && let Some(openal_path) = params.system_openal_path
        {
            args.push(format!(
                "-Dorg.lwjgl.openal.libname={}",
                openal_path.display()
            ));
        }
        args.push(format!(
            "-Djava.library.path={}",
            params.natives_dir.display()
        ));
        if params.platform.os == OsKind::Osx {
            args.push("-XstartOnFirstThread".to_string());
        }
        args.push("-cp".to_string());
        args.push(classpath);
    }

    args.push(params.merged.main_class.clone());

    if let Some(legacy_game) = &params.merged.legacy_minecraft_arguments {
        for token in legacy_game.split_whitespace() {
            args.push(expand_placeholders(token, &vars));
        }
    }
    if !params.merged.game_arguments.is_empty() {
        let game_args = expand_argument_entries(
            &params.merged.game_arguments,
            params.platform,
            params.features,
            &vars,
        );
        args.extend(game_args);
    }

    let env_vars = compute_discrete_gpu_env(
        params.platform,
        params.instance.prefer_discrete_gpu,
        params.hardware,
    );

    Ok(LaunchCommandSpec {
        program: params.java_binary.to_path_buf(),
        args,
        working_dir: params.game_dir.to_path_buf(),
        env_vars,
    })
}

pub(crate) async fn emit_event(tx: &mpsc::Sender<LaunchEvent>, event: LaunchEvent) {
    let _ = tx.send(event).await;
}

pub(crate) fn check_cancelled(cancel: &LaunchCancelToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(KosterError::LaunchError(
            "Запуск отменён пользователем".to_string(),
        ));
    }
    Ok(())
}

pub(crate) async fn wait_for_cancel(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

pub(crate) async fn run_cancellable<F, T>(cancel: &LaunchCancelToken, fut: F) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    let mut rx = cancel.subscribe();
    tokio::select! {
        biased;
        () = wait_for_cancel(&mut rx) => Err(KosterError::LaunchError(
            "Запуск отменён пользователем".to_string(),
        )),
        res = fut => res,
    }
}

/// Runs the full Minecraft preparation and launch pipeline, streaming [`LaunchEvent`]s over `events`.
///
/// Guarantees a terminal event (`GameExited` or `Failed`) is always sent before returning.
pub async fn run_launch_pipeline(
    request: LaunchRequest,
    cancel: LaunchCancelToken,
    events: mpsc::Sender<LaunchEvent>,
) {
    if let Err(err) = run_launch_inner(request, cancel.clone(), &events).await {
        if cancel.is_cancelled() {
            emit_event(
                &events,
                LaunchEvent::LogLine {
                    is_stderr: false,
                    line: "[Koster] Запуск отменён пользователем.".to_string(),
                },
            )
            .await;
            emit_event(&events, LaunchEvent::GameExited { exit_code: None }).await;
        } else {
            emit_event(
                &events,
                LaunchEvent::Failed {
                    error: err.to_string(),
                },
            )
            .await;
        }
    }
}

async fn run_launch_inner(
    mut request: LaunchRequest,
    cancel: LaunchCancelToken,
    events: &mpsc::Sender<LaunchEvent>,
) -> Result<()> {
    request.paths.ensure_base_dirs()?;
    let http = HttpClient::new(&request.config.proxy, &request.config.mirrors)?;
    let platform = Platform::current();
    let features = LaunchFeatures::default();

    // 1. Account validation & authlib-injector for Ely.by (with offline resilience)
    let mut authlib_injector_path: Option<PathBuf> = None;
    if matches!(request.account.kind, AccountKind::ElyBy { .. }) {
        emit_event(
            events,
            LaunchEvent::Stage {
                label: "Проверка сессии Ely.by...".to_string(),
                current: 0,
                total: 1,
            },
        )
        .await;

        match run_cancellable(
            &cancel,
            elyby::validate_or_refresh(&http, &mut request.account),
        )
        .await
        {
            Ok(true) => {
                let paths_clone = request.paths.clone();
                let updated_account = request.account.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(mut store) = AccountStore::load(&paths_clone) {
                        if let Some(existing) = store.get_mut(updated_account.id) {
                            *existing = updated_account;
                        } else {
                            store.upsert_elyby(updated_account);
                        }
                        if let Err(err) = store.save(&paths_clone) {
                            warn!(error = %err, "Failed to persist refreshed Ely.by token");
                        }
                    }
                })
                .await;
            }
            Ok(false) => {}
            Err(err @ (KosterError::AuthError(_) | KosterError::TwoFactorRequired)) => {
                return Err(err);
            }
            Err(
                err @ (KosterError::Http(_)
                | KosterError::NetworkRetryExhausted { .. }
                | KosterError::Io(_)),
            ) => {
                warn!(
                    error = %err,
                    "Ely.by server unreachable; continuing launch with cached token"
                );
                emit_event(
                    events,
                    LaunchEvent::LogLine {
                        is_stderr: false,
                        line: "[Koster] Сервер Ely.by недоступен, запуск в офлайн-режиме с кэшированным токеном.".to_string(),
                    },
                )
                .await;
            }
            Err(err) => return Err(err),
        }

        emit_event(
            events,
            LaunchEvent::Stage {
                label: "Подготовка authlib-injector...".to_string(),
                current: 0,
                total: 1,
            },
        )
        .await;

        let injector_jar = run_cancellable(
            &cancel,
            elyby::ensure_authlib_injector(&http, &request.paths, None),
        )
        .await?;
        authlib_injector_path = Some(injector_jar);
    } else if let AccountKind::Microsoft {
        expires_at_unix, ..
    } = request.account.kind
    {
        if let Some(client_id) = microsoft::resolve_microsoft_client_id(&request.config) {
            emit_event(
                events,
                LaunchEvent::Stage {
                    label: "Проверка сессии Microsoft...".to_string(),
                    current: 0,
                    total: 1,
                },
            )
            .await;

            match run_cancellable(
                &cancel,
                microsoft::refresh_microsoft_account(&http, &client_id, &request.account),
            )
            .await
            {
                Ok(Some(refreshed)) => {
                    request.account.username = refreshed.username.clone();
                    request.account.mc_uuid = refreshed.mc_uuid;
                    request.account.kind = AccountKind::Microsoft {
                        msa_refresh_token: refreshed.msa_refresh_token.clone(),
                        mc_access_token: refreshed.mc_access_token.clone(),
                        expires_at_unix: refreshed.expires_at_unix,
                        official_skin_url: refreshed.official_skin_url.clone(),
                    };

                    let paths_clone = request.paths.clone();
                    let updated_account = request.account.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut store) = AccountStore::load(&paths_clone) {
                            if let Some(existing) = store.get_mut(updated_account.id) {
                                *existing = updated_account;
                            } else {
                                store.upsert_microsoft(
                                    refreshed.username,
                                    refreshed.mc_uuid,
                                    refreshed.msa_refresh_token,
                                    refreshed.mc_access_token,
                                    refreshed.expires_at_unix,
                                    refreshed.official_skin_url,
                                );
                            }
                            if let Err(err) = store.save(&paths_clone) {
                                warn!(error = %err, "Failed to persist refreshed Microsoft token");
                            }
                        }
                    })
                    .await;
                }
                Ok(None) => {}
                Err(err @ KosterError::AuthError(_)) => return Err(err),
                Err(
                    err @ (KosterError::Http(_)
                    | KosterError::NetworkRetryExhausted { .. }
                    | KosterError::Io(_)),
                ) => {
                    warn!(
                        error = %err,
                        "Microsoft auth servers unreachable; continuing launch with cached token"
                    );
                    emit_event(
                        events,
                        LaunchEvent::LogLine {
                            is_stderr: false,
                            line: "[Koster] Серверы Microsoft недоступны, запуск с кэшированным токеном.".to_string(),
                        },
                    )
                    .await;
                }
                Err(err) => return Err(err),
            }
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if expires_at_unix <= now.saturating_add(300) {
                warn!("Microsoft token expired and no Azure Client ID is configured");
                emit_event(
                    events,
                    LaunchEvent::LogLine {
                        is_stderr: false,
                        line: "[Koster] Срок действия токена Microsoft истёк, а Azure Client ID не указан — лицензионные серверы могут отклонить вход (укажите Client ID в Настройках).".to_string(),
                    },
                )
                .await;
            }
        }
    }

    check_cancelled(&cancel)?;

    // 2. Fetch Vanilla Minecraft version manifest & details
    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!(
                "Загрузка метаданных Minecraft {}...",
                request.instance.mc_version
            ),
            current: 0,
            total: 1,
        },
    )
    .await;

    let vanilla_details = run_cancellable(
        &cancel,
        fetch_version_details(&http, &request.paths, &request.instance.mc_version),
    )
    .await?;

    check_cancelled(&cancel)?;

    // 3. Ensure Java runtime BEFORE Forge/NeoForge processors
    let required_java = vanilla_details.required_java_major();
    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("Подготовка Java {required_java}..."),
            current: 0,
            total: 1,
        },
    )
    .await;

    let java_progress_tx = events.clone();
    let java_progress: ProgressCallback = Arc::new(move |p: DownloadProgress| {
        let total = p.total_bytes.unwrap_or(0);
        let label = if total > 0 {
            let mb_done = p.downloaded_bytes / (1024 * 1024);
            let mb_total = total / (1024 * 1024);
            format!("Скачивание Java {required_java} ({mb_done} / {mb_total} МБ)")
        } else {
            format!(
                "Скачивание Java {required_java} ({} МБ)",
                p.downloaded_bytes / (1024 * 1024)
            )
        };
        let _ = java_progress_tx.try_send(LaunchEvent::Stage {
            label,
            current: p.downloaded_bytes,
            total,
        });
    });

    let java_runtime = run_cancellable(
        &cancel,
        java::ensure_java_runtime(
            &http,
            &request.paths,
            required_java,
            request.instance.java_path.as_deref(),
            Some(java_progress),
        ),
    )
    .await?;

    emit_event(
        events,
        LaunchEvent::LogLine {
            is_stderr: false,
            line: format!(
                "[Koster] Используется Java {} ({})",
                java_runtime.raw_version,
                java_runtime.path.display()
            ),
        },
    )
    .await;

    check_cancelled(&cancel)?;

    // 4. Download Vanilla client JAR FIRST (required by Forge/NeoForge installer processors)
    let client_download = vanilla_details
        .downloads
        .as_ref()
        .and_then(|d| d.client.as_ref())
        .ok_or_else(|| {
            KosterError::LaunchError(format!(
                "Version '{}' manifest is missing client JAR download metadata",
                vanilla_details.id
            ))
        })?;
    let client_jar_path = request
        .paths
        .versions_dir()
        .join(&vanilla_details.id)
        .join(format!("{}.jar", vanilla_details.id));

    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("Проверка клиента Minecraft {}...", vanilla_details.id),
            current: 0,
            total: 1,
        },
    )
    .await;

    run_cancellable(
        &cancel,
        http.download_file(
            &client_download.url,
            &client_jar_path,
            Some(&ExpectedHash::sha1(&client_download.sha1)),
            None,
        ),
    )
    .await?;

    check_cancelled(&cancel)?;

    // 5. Resolve mod loader overlay (Vanilla / Fabric / Forge / NeoForge)
    let concurrency = request.config.max_concurrent_downloads.max(1);
    let overlay = match &request.instance.loader {
        ModLoader::Vanilla => None,
        ModLoader::Fabric { version } => {
            emit_event(
                events,
                LaunchEvent::Stage {
                    label: "Загрузка профиля Fabric...".to_string(),
                    current: 0,
                    total: 1,
                },
            )
            .await;

            let profile = run_cancellable(
                &cancel,
                fetch_fabric_profile(&http, &request.paths, &vanilla_details.id, version),
            )
            .await?;
            Some(profile)
        }
        ModLoader::Forge { version } => {
            let profile = install_forge_like(
                &http,
                &request.paths,
                ForgeLikeKind::Forge,
                &vanilla_details.id,
                version,
                &java_runtime.path,
                &client_jar_path,
                concurrency,
                &cancel,
                events,
            )
            .await?;
            Some(profile)
        }
        ModLoader::NeoForge { version } => {
            let profile = install_forge_like(
                &http,
                &request.paths,
                ForgeLikeKind::NeoForge,
                &vanilla_details.id,
                version,
                &java_runtime.path,
                &client_jar_path,
                concurrency,
                &cancel,
                events,
            )
            .await?;
            Some(profile)
        }
    };

    let merged =
        merge_version_with_overlay(&vanilla_details, overlay.as_ref(), platform, &features)?;

    check_cancelled(&cancel)?;

    // 6. Download libraries with `Some(url)` in parallel and verify locally generated (`None`) libraries exist
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let libs_root = request.paths.libraries_dir();

    let mut download_jobs: Vec<(String, PathBuf, Option<ExpectedHash>)> = Vec::new();
    let mut local_only_paths: Vec<(String, PathBuf)> = Vec::new();

    for lib in &merged.libraries {
        let mut dest = libs_root.clone();
        for seg in lib.relative_path.split('/') {
            if !seg.is_empty() {
                dest.push(seg);
            }
        }
        if let Some(url) = &lib.url {
            download_jobs.push((url.clone(), dest, lib.sha1.as_deref().map(ExpectedHash::sha1)));
        } else {
            local_only_paths.push((lib.name.clone(), dest));
        }
    }

    download_batch_parallel(
        &http,
        download_jobs,
        Arc::clone(&semaphore),
        &cancel,
        events,
        "Скачивание библиотек",
        1,
    )
    .await?;

    for (lib_name, path) in local_only_paths {
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Err(KosterError::LaunchError(format!(
                "Локальная библиотека загрузчика '{lib_name}' не найдена на диске: {}",
                path.display()
            )));
        }
    }

    check_cancelled(&cancel)?;

    // 7. Create natives dir (+ java/jna/lwjgl/netty subdirs for MC 26.4+) & extract legacy natives
    let natives_dir = request
        .paths
        .versions_dir()
        .join(&merged.mc_version)
        .join("natives");
    tokio::fs::create_dir_all(&natives_dir).await?;
    for sub in NATIVES_SUBDIRS {
        tokio::fs::create_dir_all(natives_dir.join(sub)).await?;
    }

    let native_libs: Vec<(PathBuf, Vec<String>)> = merged
        .libraries
        .iter()
        .filter(|lib| lib.is_native)
        .map(|lib| {
            let mut p = libs_root.clone();
            for seg in lib.relative_path.split('/') {
                if !seg.is_empty() {
                    p.push(seg);
                }
            }
            (p, lib.extract_exclude.clone())
        })
        .collect();

    if !native_libs.is_empty() {
        emit_event(
            events,
            LaunchEvent::Stage {
                label: "Распаковка нативных библиотек...".to_string(),
                current: 0,
                total: native_libs.len() as u64,
            },
        )
        .await;

        let natives_dir_clone = natives_dir.clone();
        run_cancellable(&cancel, async move {
            tokio::task::spawn_blocking(move || -> Result<()> {
                for (jar_path, excludes) in native_libs {
                    extract_zip_safe(&jar_path, &natives_dir_clone, &excludes)?;
                }
                Ok(())
            })
            .await
            .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))?
        })
        .await?;
    }

    check_cancelled(&cancel)?;

    // 8. Fetch asset index and download all asset objects in parallel
    if let Some(asset_index_ref) = &merged.asset_index_ref {
        emit_event(
            events,
            LaunchEvent::Stage {
                label: "Загрузка индекса ассетов...".to_string(),
                current: 0,
                total: 1,
            },
        )
        .await;

        let asset_index = run_cancellable(
            &cancel,
            fetch_asset_index(&http, &request.paths, asset_index_ref),
        )
        .await?;

        let objects_root = request.paths.assets_dir().join("objects");
        let mut seen_hashes = std::collections::HashSet::with_capacity(asset_index.objects.len());
        let mut asset_jobs = Vec::with_capacity(asset_index.objects.len());

        for obj in asset_index.objects.values() {
            if obj.hash.len() < 2 || !seen_hashes.insert(obj.hash.clone()) {
                continue;
            }
            let prefix = &obj.hash[..2];
            let url = format!("https://resources.download.minecraft.net/{prefix}/{}", obj.hash);
            let dest = objects_root.join(prefix).join(&obj.hash);
            asset_jobs.push((url, dest, Some(ExpectedHash::sha1(&obj.hash))));
        }

        download_batch_parallel(
            &http,
            asset_jobs,
            Arc::clone(&semaphore),
            &cancel,
            events,
            "Скачивание ассетов",
            16,
        )
        .await?;
    }

    check_cancelled(&cancel)?;

    // 9. Resolve hardware if prefer_discrete_gpu is active on Linux and caller didn't pass one
    let hardware_profile = if request.instance.prefer_discrete_gpu && platform.os == OsKind::Linux {
        match request.hardware {
            Some(hw) => Some(hw),
            None => tokio::task::spawn_blocking(detect_hardware).await.ok(),
        }
    } else {
        request.hardware
    };

    // 10. Sync local skin (if set) & build launch command
    let instance_mgr = InstanceManager::new(request.paths.clone());
    let game_dir = instance_mgr.game_dir(&request.instance.id)?;
    tokio::fs::create_dir_all(&game_dir).await?;

    {
        let skin_paths = request.paths.clone();
        let skin_game_dir = game_dir.clone();
        let skin_account = request.account.clone();
        match tokio::task::spawn_blocking(move || {
            sync_local_skin_for_launch(&skin_paths, &skin_game_dir, &skin_account)
        })
        .await
        {
            Ok(Ok(AppliedSkinMode::CustomSkinLoader)) => {
                emit_event(
                    events,
                    LaunchEvent::LogLine {
                        is_stderr: false,
                        line: format!(
                            "[Koster] Применён локальный скин для «{}» через CustomSkinLoader.",
                            request.account.username
                        ),
                    },
                )
                .await;
            }
            Ok(Ok(AppliedSkinMode::VanillaResourcePack)) => {
                emit_event(
                    events,
                    LaunchEvent::LogLine {
                        is_stderr: false,
                        line: format!(
                            "[Koster] Применён локальный скин для «{}» через авто-ресурспак koster-local-skin.zip.",
                            request.account.username
                        ),
                    },
                )
                .await;
            }
            Ok(Ok(AppliedSkinMode::None)) => {}
            Ok(Err(err)) => {
                warn!(error = %err, "Failed to synchronize local skin before launch");
            }
            Err(err) => {
                warn!(error = %err, "Skin sync background task failed");
            }
        }
    }

    let system_openal_path = detect_system_openal_linux();

    let spec = build_launch_command(&BuildCommandParams {
        java_binary: &java_runtime.path,
        merged: &merged,
        instance: &request.instance,
        config: &request.config,
        account: &request.account,
        paths: &request.paths,
        game_dir: &game_dir,
        natives_dir: &natives_dir,
        client_jar: &client_jar_path,
        authlib_injector: authlib_injector_path.as_deref(),
        platform,
        features: &features,
        hardware: hardware_profile.as_ref(),
        system_openal_path: system_openal_path.as_deref(),
    })?;

    if let Some(openal_flag) = spec
        .args
        .iter()
        .find(|a| a.starts_with("-Dorg.lwjgl.openal.libname="))
    {
        emit_event(
            events,
            LaunchEvent::LogLine {
                is_stderr: false,
                line: format!("[Koster] Системный OpenAL (PipeWire): {openal_flag}"),
            },
        )
        .await;
    }

    if !spec.env_vars.is_empty() {
        let envs_display = spec
            .env_vars
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        emit_event(
            events,
            LaunchEvent::LogLine {
                is_stderr: false,
                line: format!("[Koster] Дискретная GPU: {envs_display}"),
            },
        )
        .await;
    }

    emit_event(
        events,
        LaunchEvent::Stage {
            label: "Запуск Minecraft...".to_string(),
            current: 1,
            total: 1,
        },
    )
    .await;

    debug!(
        program = %spec.program.display(),
        working_dir = %spec.working_dir.display(),
        arg_count = spec.args.len(),
        "Spawning Minecraft process"
    );

    // 11. Spawn process with piped stdout/stderr (cleaned from Linux AppImage env overrides)
    let mut cmd = Command::new(&spec.program);
    strip_appimage_env_from_tokio(&mut cmd);
    cmd.args(&spec.args)
        .current_dir(&spec.working_dir)
        .envs(spec.env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|err| {
        KosterError::LaunchError(format!(
            "Не удалось запустить Java ({}): {err}",
            spec.program.display()
        ))
    })?;

    let pid = child.id().unwrap_or(0);
    info!(pid, instance = %request.instance.id, "Minecraft process started");

    // Persist last_played_unix
    let mut updated_instance = request.instance.clone();
    updated_instance.last_played_unix = Some(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    );
    let mgr_clone = instance_mgr.clone();
    let _ = tokio::task::spawn_blocking(move || {
        if let Err(err) = mgr_clone.update(&updated_instance) {
            warn!(error = %err, "Failed to update instance last_played_unix");
        }
    })
    .await;

    emit_event(events, LaunchEvent::GameStarted { pid }).await;

    // Stream stdout & stderr concurrently
    let stdout_task = child.stdout.take().map(|stdout| {
        let tx = events.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx
                    .send(LaunchEvent::LogLine {
                        is_stderr: false,
                        line,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        })
    });

    let stderr_task = child.stderr.take().map(|stderr| {
        let tx = events.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx
                    .send(LaunchEvent::LogLine {
                        is_stderr: true,
                        line,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        })
    });

    let mut cancel_rx = cancel.subscribe();
    let exit_status = tokio::select! {
        status = child.wait() => status?,
        () = wait_for_cancel(&mut cancel_rx) => {
            info!(pid, "Stopping Minecraft process on user request");
            emit_event(
                events,
                LaunchEvent::LogLine {
                    is_stderr: false,
                    line: "[Koster] Мягкая остановка Minecraft по запросу пользователя...".to_string(),
                },
            ).await;
            #[cfg(unix)]
            {
                if let Some(child_pid) = child.id() {
                    let mut term_cmd = std::process::Command::new("kill");
                    strip_appimage_env_from_std(&mut term_cmd);
                    let _ = term_cmd
                        .args(["-TERM", &child_pid.to_string()])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                match tokio::time::timeout(std::time::Duration::from_secs(4), child.wait()).await {
                    Ok(res) => res?,
                    Err(_) => {
                        warn!(pid, "Minecraft did not exit within 4s after SIGTERM; sending SIGKILL");
                        emit_event(
                            events,
                            LaunchEvent::LogLine {
                                is_stderr: false,
                                line: "[Koster] Процесс Minecraft не завершился за 4 с — принудительная остановка.".to_string(),
                            },
                        ).await;
                        let _ = child.kill().await;
                        child.wait().await?
                    }
                }
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill().await;
                child.wait().await?
            }
        }
    };

    if let Some(handle) = stdout_task {
        let _ = handle.await;
    }
    if let Some(handle) = stderr_task {
        let _ = handle.await;
    }

    let exit_code = exit_status.code();
    info!(pid, ?exit_code, "Minecraft process exited");
    emit_event(events, LaunchEvent::GameExited { exit_code }).await;

    Ok(())
}

pub(crate) async fn download_batch_parallel(
    http: &HttpClient,
    jobs: Vec<(String, PathBuf, Option<ExpectedHash>)>,
    semaphore: Arc<Semaphore>,
    cancel: &LaunchCancelToken,
    events: &mpsc::Sender<LaunchEvent>,
    stage_prefix: &'static str,
    emit_every: u64,
) -> Result<()> {
    let total = jobs.len() as u64;
    if total == 0 {
        return Ok(());
    }

    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("{stage_prefix} (0/{total})"),
            current: 0,
            total,
        },
    )
    .await;

    let completed = Arc::new(AtomicU64::new(0));
    let mut join_set = tokio::task::JoinSet::new();

    for (url, dest, expected) in jobs {
        let http_c = http.clone();
        let sem_c = Arc::clone(&semaphore);
        let cancel_c = cancel.clone();
        let completed_c = Arc::clone(&completed);
        let events_c = events.clone();

        join_set.spawn(async move {
            let permit = run_cancellable(&cancel_c, async {
                sem_c
                    .acquire_owned()
                    .await
                    .map_err(|_| KosterError::LaunchError("Download semaphore closed".to_string()))
            })
            .await?;

            check_cancelled(&cancel_c)?;

            run_cancellable(
                &cancel_c,
                http_c.download_file(&url, &dest, expected.as_ref(), None),
            )
            .await?;

            drop(permit);

            let done = completed_c.fetch_add(1, Ordering::SeqCst) + 1;
            if done == total || done.is_multiple_of(emit_every.max(1)) {
                let _ = events_c.try_send(LaunchEvent::Stage {
                    label: format!("{stage_prefix} ({done}/{total})"),
                    current: done,
                    total,
                });
            }

            Ok::<(), KosterError>(())
        });
    }

    while let Some(res) = join_set.join_next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                join_set.abort_all();
                return Err(err);
            }
            Err(join_err) => {
                join_set.abort_all();
                return Err(KosterError::LaunchError(format!(
                    "Download worker failed: {join_err}"
                )));
            }
        }
    }

    emit_event(
        events,
        LaunchEvent::Stage {
            label: format!("{stage_prefix} ({total}/{total})"),
            current: total,
            total,
        },
    )
    .await;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::offline_minecraft_uuid;
    use crate::minecraft::fabric::ResolvedLibrary;
    use crate::minecraft::manifest::StringOrVec;
    use crate::minecraft::rules::{ArchKind, OsRule, Rule};
    use tempfile::tempdir;
    use uuid::Uuid;

    fn sample_merged_modern() -> MergedVersion {
        MergedVersion {
            version_name: "1.21.4".to_string(),
            mc_version: "1.21.4".to_string(),
            version_type: "release".to_string(),
            main_class: "net.minecraft.client.main.Main".to_string(),
            jvm_arguments: vec![
                ArgumentEntry::Conditional {
                    rules: vec![Rule {
                        action: "allow".to_string(),
                        os: Some(OsRule {
                            name: Some("osx".to_string()),
                            arch: None,
                            version: None,
                        }),
                        features: None,
                    }],
                    value: StringOrVec::Single("-XstartOnFirstThread".to_string()),
                },
                ArgumentEntry::Simple("-Djava.library.path=${natives_directory}".to_string()),
                ArgumentEntry::Simple("-Dminecraft.launcher.brand=${launcher_name}".to_string()),
                ArgumentEntry::Simple("-cp".to_string()),
                ArgumentEntry::Simple("${classpath}".to_string()),
            ],
            game_arguments: vec![
                ArgumentEntry::Simple("--username".to_string()),
                ArgumentEntry::Simple("${auth_player_name}".to_string()),
                ArgumentEntry::Simple("--version".to_string()),
                ArgumentEntry::Simple("${version_name}".to_string()),
                ArgumentEntry::Simple("--gameDir".to_string()),
                ArgumentEntry::Simple("${game_directory}".to_string()),
                ArgumentEntry::Simple("--uuid".to_string()),
                ArgumentEntry::Simple("${auth_uuid}".to_string()),
                ArgumentEntry::Simple("--accessToken".to_string()),
                ArgumentEntry::Simple("${auth_access_token}".to_string()),
                ArgumentEntry::Simple("--userType".to_string()),
                ArgumentEntry::Simple("${user_type}".to_string()),
            ],
            legacy_minecraft_arguments: None,
            libraries: vec![ResolvedLibrary {
                name: "com.mojang:authlib:6.0.57".to_string(),
                key: ("com.mojang".to_string(), "authlib".to_string(), None),
                relative_path: "com/mojang/authlib/6.0.57/authlib-6.0.57.jar".to_string(),
                url: Some(
                    "https://libraries.minecraft.net/com/mojang/authlib/6.0.57/authlib-6.0.57.jar"
                        .to_string(),
                ),
                sha1: None,
                is_native: false,
                extract_exclude: Vec::new(),
            }],
            client_jar_url: "https://piston-data.mojang.com/client.jar".to_string(),
            client_jar_sha1: "0000".to_string(),
            asset_index_ref: None,
            assets_name: "19".to_string(),
            required_java_major: 21,
        }
    }

    fn sample_merged_legacy() -> MergedVersion {
        MergedVersion {
            version_name: "1.12.2".to_string(),
            mc_version: "1.12.2".to_string(),
            version_type: "release".to_string(),
            main_class: "net.minecraft.client.main.Main".to_string(),
            jvm_arguments: Vec::new(),
            game_arguments: Vec::new(),
            legacy_minecraft_arguments: Some(
                "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name} --uuid ${auth_uuid} --accessToken ${auth_access_token} --userProperties ${user_properties} --userType ${user_type}".to_string()
            ),
            libraries: vec![ResolvedLibrary {
                name: "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly".to_string(),
                key: ("org.lwjgl.lwjgl".to_string(), "lwjgl".to_string(), None),
                relative_path: "org/lwjgl/lwjgl/lwjgl/2.9.4-nightly/lwjgl-2.9.4-nightly.jar"
                    .to_string(),
                url: Some("https://libraries.minecraft.net/lwjgl.jar".to_string()),
                sha1: None,
                is_native: false,
                extract_exclude: Vec::new(),
            }],
            client_jar_url: "https://piston-data.mojang.com/1.12.2.jar".to_string(),
            client_jar_sha1: "1111".to_string(),
            asset_index_ref: None,
            assets_name: "1.12".to_string(),
            required_java_major: 8,
        }
    }

    #[test]
    fn build_launch_command_modern_elyby_places_javaagent_before_cp() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let config = AppConfig::default();
        let instance = InstanceConfig {
            id: "survival".to_string(),
            name: "Survival".to_string(),
            mc_version: "1.21.4".to_string(),
            loader: ModLoader::Vanilla,
            memory_mb: Some(6144),
            java_path: None,
            jvm_args: vec!["-XX:+UseG1GC".to_string()],
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: 0,
            last_played_unix: None,
        };
        let account = Account {
            id: Uuid::new_v4(),
            username: "ElyHero".to_string(),
            mc_uuid: Uuid::parse_str("5627dd98-e6be-3c21-b8a8-e92344183641").unwrap(),
            kind: AccountKind::ElyBy {
                access_token: Some("ely-secret-token".to_string()),
                client_token: "cli-123".to_string(),
            },
            skin_file: None,
            skin_model: crate::accounts::SkinModel::Classic,
        };

        let merged = sample_merged_modern();
        let injector = tmp.path().join("authlib-injector.jar");
        let game_dir = paths.instance_dir("survival").join("game");
        let natives_dir = paths.versions_dir().join("1.21.4").join("natives");
        let client_jar = paths.versions_dir().join("1.21.4").join("1.21.4.jar");

        let spec = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("/usr/bin/java"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: Some(&injector),
            platform: Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: None,
        })
        .unwrap();

        let agent_arg = format!("-javaagent:{}=ely.by", injector.display());
        let agent_idx = spec.args.iter().position(|a| a == &agent_arg).unwrap();
        let cp_idx = spec.args.iter().position(|a| a == "-cp").unwrap();
        assert!(agent_idx < cp_idx, "-javaagent must appear before -cp");

        assert!(!spec.args.iter().any(|a| a == "-XstartOnFirstThread"));
        assert!(spec.args.contains(&"-Xmx6144M".to_string()));
        assert!(spec.args.contains(&"-XX:+UseG1GC".to_string()));
        assert!(spec.args.contains(&"-Dminecraft.launcher.brand=Koster".to_string()));
        assert!(spec.args.contains(&"ely-secret-token".to_string()));
        assert!(spec.args.contains(&"mojang".to_string()));
        assert!(spec.args.contains(&"5627dd98e6be3c21b8a8e92344183641".to_string()));
    }

    #[test]
    fn build_launch_command_microsoft_uses_msa_and_omits_javaagent() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let config = AppConfig::default();
        let instance = InstanceConfig {
            id: "official".to_string(),
            name: "Official".to_string(),
            mc_version: "1.21.4".to_string(),
            loader: ModLoader::Vanilla,
            memory_mb: Some(4096),
            java_path: None,
            jvm_args: Vec::new(),
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: 0,
            last_played_unix: None,
        };
        let account = Account {
            id: Uuid::new_v4(),
            username: "Notch".to_string(),
            mc_uuid: Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap(),
            kind: AccountKind::Microsoft {
                msa_refresh_token: "refresh-tok".to_string(),
                mc_access_token: "mc-live-jwt".to_string(),
                expires_at_unix: 9_999_999_999,
                official_skin_url: None,
            },
            skin_file: None,
            skin_model: crate::accounts::SkinModel::Classic,
        };

        let merged = sample_merged_modern();
        let injector = tmp.path().join("authlib-injector.jar");
        let game_dir = paths.instance_dir("official").join("game");
        let natives_dir = paths.versions_dir().join("1.21.4").join("natives");
        let client_jar = paths.versions_dir().join("1.21.4").join("1.21.4.jar");

        let spec = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("/usr/bin/java"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: Some(&injector),
            platform: Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: None,
        })
        .unwrap();

        assert!(
            !spec.args.iter().any(|a| a.starts_with("-javaagent:")),
            "Microsoft licensed launch must NEVER attach authlib-injector"
        );
        assert!(spec.args.contains(&"msa".to_string()));
        assert!(spec.args.contains(&"mc-live-jwt".to_string()));
        assert!(spec.args.contains(&"069a79f444e94726a5befca90e38aaf5".to_string()));
    }

    #[test]
    fn build_launch_command_legacy_offline_omits_javaagent_and_expands_minecraft_args() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let config = AppConfig::default();
        let instance = InstanceConfig {
            id: "classic".to_string(),
            name: "Classic 1.12.2".to_string(),
            mc_version: "1.12.2".to_string(),
            loader: ModLoader::Vanilla,
            memory_mb: None,
            java_path: None,
            jvm_args: Vec::new(),
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: 0,
            last_played_unix: None,
        };
        let account = Account {
            id: Uuid::new_v4(),
            username: "Steve".to_string(),
            mc_uuid: offline_minecraft_uuid("Steve"),
            kind: AccountKind::Offline,
            skin_file: None,
            skin_model: crate::accounts::SkinModel::Classic,
        };

        let merged = sample_merged_legacy();
        let game_dir = paths.instance_dir("classic").join("game");
        let natives_dir = paths.versions_dir().join("1.12.2").join("natives");
        let client_jar = paths.versions_dir().join("1.12.2").join("1.12.2.jar");

        let spec = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("C:\\Java\\bin\\java.exe"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: None,
            platform: Platform {
                os: OsKind::Windows,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: None,
        })
        .unwrap();

        assert!(!spec.args.iter().any(|a| a.starts_with("-javaagent:")));

        let cp_idx = spec.args.iter().position(|a| a == "-cp").unwrap();
        let cp_val = &spec.args[cp_idx + 1];
        assert!(cp_val.contains(';'), "Windows classpath must use ';'");

        assert!(spec.args.contains(&"Steve".to_string()));
        assert!(spec.args.contains(&"1.12.2".to_string()));
        assert!(spec.args.contains(&"0".to_string()));
        assert!(spec.args.contains(&"{}".to_string()));
        assert!(spec.args.contains(&"legacy".to_string()));
        assert!(spec.args.contains(&format!("-Djava.library.path={}", natives_dir.display())));
    }

    #[test]
    fn build_launch_command_appends_client_jar_to_ignore_list_without_duplicates() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let config = AppConfig::default();
        let instance = InstanceConfig {
            id: "neoforge-pack".to_string(),
            name: "NeoForge".to_string(),
            mc_version: "1.21.4".to_string(),
            loader: ModLoader::NeoForge {
                version: "21.4.161".to_string(),
            },
            memory_mb: Some(6144),
            java_path: None,
            jvm_args: Vec::new(),
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: 0,
            last_played_unix: None,
        };
        let account = Account {
            id: Uuid::new_v4(),
            username: "Steve".to_string(),
            mc_uuid: offline_minecraft_uuid("Steve"),
            kind: AccountKind::Offline,
            skin_file: None,
            skin_model: crate::accounts::SkinModel::Classic,
        };

        let mut merged = sample_merged_modern();
        merged.jvm_arguments.push(ArgumentEntry::Simple(
            "-DignoreList=bootstraplauncher,securejarhandler,asm-commons".to_string(),
        ));

        let game_dir = paths.instance_dir("neoforge-pack").join("game");
        let natives_dir = paths.versions_dir().join("1.21.4").join("natives");
        let client_jar = paths.versions_dir().join("1.21.4").join("1.21.4.jar");

        let spec = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("/usr/bin/java"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: None,
            platform: Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: None,
        })
        .unwrap();

        assert!(spec.args.contains(&"-DignoreList=bootstraplauncher,securejarhandler,asm-commons,1.21.4.jar".to_string()));

        // Calling helper again must not duplicate `1.21.4.jar`
        let mut duplicate_check = vec![
            "-DignoreList=bootstraplauncher,1.21.4.jar,asm".to_string(),
        ];
        ensure_client_in_ignore_list(&mut duplicate_check, &client_jar);
        assert_eq!(
            duplicate_check[0],
            "-DignoreList=bootstraplauncher,1.21.4.jar,asm"
        );
    }

    #[test]
    fn build_launch_command_injects_system_openal_on_linux_without_duplicates() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let config = AppConfig::default();
        let mut instance = InstanceConfig {
            id: "mc-1-16-5".to_string(),
            name: "MC 1.16.5".to_string(),
            mc_version: "1.16.5".to_string(),
            loader: ModLoader::Vanilla,
            memory_mb: Some(4096),
            java_path: None,
            jvm_args: Vec::new(),
            prefer_discrete_gpu: false,
            icon_file: None,
            background_file: None,
            created_at_unix: 0,
            last_played_unix: None,
        };
        let account = Account {
            id: Uuid::new_v4(),
            username: "Steve".to_string(),
            mc_uuid: offline_minecraft_uuid("Steve"),
            kind: AccountKind::Offline,
            skin_file: None,
            skin_model: crate::accounts::SkinModel::Classic,
        };

        let mut merged = sample_merged_modern();
        merged.libraries.push(crate::minecraft::fabric::ResolvedLibrary {
            name: "org.lwjgl:lwjgl-openal:3.2.2".to_string(),
            key: (
                "org.lwjgl".to_string(),
                "lwjgl-openal".to_string(),
                None,
            ),
            relative_path: "org/lwjgl/lwjgl-openal/3.2.2/lwjgl-openal-3.2.2.jar".to_string(),
            url: None,
            sha1: None,
            is_native: false,
            extract_exclude: Vec::new(),
        });

        let game_dir = paths.instance_dir("mc-1-16-5").join("game");
        let natives_dir = paths.versions_dir().join("1.16.5").join("natives");
        let client_jar = paths.versions_dir().join("1.16.5").join("1.16.5.jar");
        let openal_sys = Path::new("/usr/lib/libopenal.so.1");

        // 1. Linux + lwjgl-openal -> injects `-Dorg.lwjgl.openal.libname=...` BEFORE `-cp` and main_class
        let spec = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("/usr/bin/java"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: None,
            platform: Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: Some(openal_sys),
        })
        .unwrap();

        let expected_flag = "-Dorg.lwjgl.openal.libname=/usr/lib/libopenal.so.1";
        let openal_idx = spec.args.iter().position(|a| a == expected_flag).unwrap();
        let cp_idx = spec.args.iter().position(|a| a == "-cp").unwrap();
        let main_idx = spec
            .args
            .iter()
            .position(|a| a == &merged.main_class)
            .unwrap();
        assert!(openal_idx < cp_idx);
        assert!(openal_idx < main_idx);

        // 2. If user already provided `-Dorg.lwjgl.openal.libname=...`, never duplicate it
        instance
            .jvm_args
            .push("-Dorg.lwjgl.openal.libname=/custom/libopenal.so".to_string());
        let spec_custom = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("/usr/bin/java"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: None,
            platform: Platform {
                os: OsKind::Linux,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: Some(openal_sys),
        })
        .unwrap();

        let openal_flags: Vec<&String> = spec_custom
            .args
            .iter()
            .filter(|a| a.starts_with("-Dorg.lwjgl.openal.libname="))
            .collect();
        assert_eq!(openal_flags, vec!["-Dorg.lwjgl.openal.libname=/custom/libopenal.so"]);

        // 3. Non-Linux platform does not inject Linux system OpenAL flag
        instance.jvm_args.clear();
        let spec_win = build_launch_command(&BuildCommandParams {
            java_binary: Path::new("C:\\Java\\bin\\java.exe"),
            merged: &merged,
            instance: &instance,
            config: &config,
            account: &account,
            paths: &paths,
            game_dir: &game_dir,
            natives_dir: &natives_dir,
            client_jar: &client_jar,
            authlib_injector: None,
            platform: Platform {
                os: OsKind::Windows,
                arch: ArchKind::X86_64,
            },
            features: &LaunchFeatures::default(),
            hardware: None,
            system_openal_path: Some(openal_sys),
        })
        .unwrap();
        assert!(!spec_win
            .args
            .iter()
            .any(|a| a.starts_with("-Dorg.lwjgl.openal.libname=")));
    }
}
