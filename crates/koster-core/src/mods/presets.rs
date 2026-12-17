use std::fs;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

use crate::error::{KosterError, Result};
use crate::fs_util::write_json_atomic;
use crate::hardware::{GpuVendor, HardwareProfile};
use crate::instances::{InstanceManager, ModLoader};
use crate::mods::conflicts::{
    ConflictSeverity, canonical_mod_keys_for_entry, canonical_mod_keys_from_parts,
    check_candidate_conflicts,
};
use crate::mods::local::list_installed_mods;
use crate::mods::modrinth::{
    MODRINTH_API_BASE, install_modrinth_project, install_modrinth_project_with_base,
};
use crate::mods::types::{ContentKind, InstallModOutcome, InstalledModEntry};
use crate::net::HttpClient;
use crate::optimizer::{PerformanceTier, classify_hardware, record_optimization_mods_report};

/// Descriptor of a hardware-tailored FPS optimization mod candidate from Modrinth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OptimizationModSpec {
    pub slug: &'static str,
    pub fallback_slug: Option<&'static str>,
    pub is_renderer: bool,
    pub reason: &'static str,
}

/// Summary produced after running [`install_optimization_mods`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizationModsReport {
    pub installed: Vec<String>,
    pub skipped_incompatible: Vec<String>,
    pub skipped_conflict: Vec<String>,
    pub already_present: Vec<String>,
    pub installed_filenames: Vec<String>,
}

/// Returns `true` when the primary GPU is an NVIDIA Turing (GTX 16xx / RTX 20xx+) or newer GPU
/// capable of Mesh Shaders required by `nvidium`.
pub fn is_nvidia_turing_plus(hw: &HardwareProfile) -> bool {
    let Some(gpu) = &hw.primary_gpu else {
        return false;
    };
    if gpu.vendor != GpuVendor::Nvidia {
        return false;
    }
    let lower = gpu.name.to_ascii_lowercase();
    lower.contains("rtx")
        || lower.contains("gtx 16")
        || lower.contains("1650")
        || lower.contains("1660")
}

/// Selects the optimal set of Modrinth FPS optimization mods for the given hardware and mod loader.
pub fn select_optimization_mod_slugs(
    hw: &HardwareProfile,
    loader: &ModLoader,
) -> Vec<OptimizationModSpec> {
    let is_low = classify_hardware(hw) == PerformanceTier::Low;

    match loader {
        ModLoader::Vanilla => Vec::new(),
        ModLoader::Fabric { .. } => {
            let mut mods = vec![
                OptimizationModSpec {
                    slug: "sodium",
                    fallback_slug: None,
                    is_renderer: true,
                    reason: "Быстрый рендерер чанков",
                },
                OptimizationModSpec {
                    slug: "lithium",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Оптимизация физики, ИИ и тиков мира",
                },
                OptimizationModSpec {
                    slug: "ferrite-core",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Снижение потребления ОЗУ",
                },
                OptimizationModSpec {
                    slug: "immediatelyfast",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение UI, сущностей и текста",
                },
                OptimizationModSpec {
                    slug: "entityculling",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Отсечение невидимых сущностей",
                },
                OptimizationModSpec {
                    slug: "modernfix",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение загрузки и фиксы памяти",
                },
            ];

            if is_low {
                mods.push(OptimizationModSpec {
                    slug: "dynamic-fps",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Экономия ресурсов в фоне",
                });
                mods.push(OptimizationModSpec {
                    slug: "moreculling",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Дополнительное отсечение граней",
                });
            }

            if is_nvidia_turing_plus(hw) {
                mods.push(OptimizationModSpec {
                    slug: "nvidium",
                    fallback_slug: None,
                    is_renderer: true,
                    reason: "Mesh Shaders рендерер для NVIDIA Turing+",
                });
            }

            mods
        }
        ModLoader::NeoForge { .. } => {
            let mut mods = vec![
                OptimizationModSpec {
                    slug: "sodium",
                    fallback_slug: Some("embeddium"),
                    is_renderer: true,
                    reason: "Быстрый рендерер чанков",
                },
                OptimizationModSpec {
                    slug: "lithium",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Оптимизация физики, ИИ и тиков мира",
                },
                OptimizationModSpec {
                    slug: "ferrite-core",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Снижение потребления ОЗУ",
                },
                OptimizationModSpec {
                    slug: "immediatelyfast",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение UI, сущностей и текста",
                },
                OptimizationModSpec {
                    slug: "entityculling",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Отсечение невидимых сущностей",
                },
                OptimizationModSpec {
                    slug: "modernfix",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение загрузки и фиксы памяти",
                },
            ];

            if is_low {
                mods.push(OptimizationModSpec {
                    slug: "dynamic-fps",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Экономия ресурсов в фоне",
                });
                mods.push(OptimizationModSpec {
                    slug: "moreculling",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Дополнительное отсечение граней",
                });
            }

            mods
        }
        ModLoader::Forge { .. } => {
            let mut mods = vec![
                OptimizationModSpec {
                    slug: "embeddium",
                    fallback_slug: None,
                    is_renderer: true,
                    reason: "Быстрый рендерер чанков (порт Sodium для Forge)",
                },
                OptimizationModSpec {
                    slug: "ferrite-core",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Снижение потребления ОЗУ",
                },
                OptimizationModSpec {
                    slug: "modernfix",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение загрузки и фиксы памяти",
                },
                OptimizationModSpec {
                    slug: "entityculling",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Отсечение невидимых сущностей",
                },
                OptimizationModSpec {
                    slug: "immediatelyfast",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Ускорение UI, сущностей и текста",
                },
            ];

            if is_low {
                mods.push(OptimizationModSpec {
                    slug: "dynamic-fps",
                    fallback_slug: None,
                    is_renderer: false,
                    reason: "Экономия ресурсов в фоне",
                });
            }

            mods
        }
    }
}

/// Checks active `.jar` filenames in `game/mods/` for OptiFine / OptiFabric renderer conflicts.
///
/// Disabled files (`*.jar.disabled`) are ignored.
pub fn detect_conflicting_renderer(installed_files: &[String]) -> Option<String> {
    for fname in installed_files {
        let lower = fname.to_ascii_lowercase();
        if !lower.ends_with(".jar") {
            continue;
        }
        if lower.contains("optifine") || lower.contains("optifabric") {
            return Some(fname.clone());
        }
    }
    None
}

fn is_mod_already_active(slug: &str, installed: &[InstalledModEntry]) -> bool {
    let target_keys = canonical_mod_keys_from_parts(Some(slug), None, None);
    if target_keys.is_empty() {
        return false;
    }

    installed.iter().filter(|e| e.enabled).any(|entry| {
        let entry_keys = canonical_mod_keys_for_entry(entry);
        target_keys.iter().any(|k| entry_keys.contains(k))
    })
}

fn find_blocking_conflict(slug: &str, installed: &[InstalledModEntry]) -> Option<String> {
    let conflicts = check_candidate_conflicts("", slug, slug, &[], installed);
    let is_nvidium = slug.eq_ignore_ascii_case("nvidium");

    let blocking = conflicts.into_iter().find(|c| {
        c.severity == ConflictSeverity::Error
            || (is_nvidium && c.severity == ConflictSeverity::Warning)
    })?;

    Some(format!("{slug} (конфликт с {})", blocking.mod_b_name))
}

async fn load_installed_mods_async(
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<Vec<InstalledModEntry>> {
    let mgr_list = mgr.clone();
    let inst_list = instance_id.to_string();
    tokio::task::spawn_blocking(move || list_installed_mods(&mgr_list, &inst_list))
        .await
        .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))?
}

/// Installs compatible FPS optimization mods from Modrinth tailored to `hw`, skipping already-installed
/// mods (including manual JARs and CurseForge mods) and conflicting mods via `conflicts.rs`, and records
/// the full report in `optimization_backup.json` so 1-click revert removes only optimizer-installed mods.
pub async fn install_optimization_mods(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
    hw: &HardwareProfile,
) -> Result<OptimizationModsReport> {
    install_optimization_mods_with_base(http, MODRINTH_API_BASE, mgr, instance_id, hw).await
}

/// Testable variant of [`install_optimization_mods`] accepting a custom Modrinth API base URL.
pub async fn install_optimization_mods_with_base(
    http: &HttpClient,
    base_url: &str,
    mgr: &InstanceManager,
    instance_id: &str,
    hw: &HardwareProfile,
) -> Result<OptimizationModsReport> {
    let instance = mgr.get(instance_id)?;
    let specs = select_optimization_mod_slugs(hw, &instance.loader);
    let mut report = OptimizationModsReport::default();

    if specs.is_empty() {
        return Ok(report);
    }

    let mut installed_entries = load_installed_mods_async(mgr, instance_id).await?;

    for spec in specs {
        // 1. Skip without network request if primary mod (or its fallback) is already active
        //    (covers manually dropped JARs and CurseForge mods via canonical keys!)
        if is_mod_already_active(spec.slug, &installed_entries) {
            report.already_present.push(spec.slug.to_string());
            continue;
        }
        if let Some(fallback) = spec.fallback_slug
            && is_mod_already_active(fallback, &installed_entries)
        {
            report.already_present.push(fallback.to_string());
            continue;
        }

        // 2. Full conflict check via conflicts.rs (Error conflicts + Nvidium<->Iris warning)
        if let Some(conflict_msg) = find_blocking_conflict(spec.slug, &installed_entries) {
            warn!(
                mod_slug = spec.slug,
                conflict = %conflict_msg,
                "Skipping optimization mod due to conflict"
            );
            report.skipped_conflict.push(conflict_msg);
            continue;
        }

        let primary_res = install_modrinth_project_with_base(
            http,
            base_url,
            mgr,
            instance_id,
            spec.slug,
            None,
            None,
            &instance.mc_version,
            &instance.loader,
            ContentKind::Mods,
            true,
            None,
            None,
        )
        .await;

        let (chosen_slug, final_res) = match primary_res {
            Err(KosterError::ModNotCompatible(_)) if spec.fallback_slug.is_some() => {
                if let Some(fallback) = spec.fallback_slug {
                    if is_mod_already_active(fallback, &installed_entries) {
                        report.already_present.push(fallback.to_string());
                        continue;
                    }
                    if let Some(conflict_msg) = find_blocking_conflict(fallback, &installed_entries)
                    {
                        warn!(
                            mod_slug = fallback,
                            conflict = %conflict_msg,
                            "Skipping fallback optimization mod due to conflict"
                        );
                        report.skipped_conflict.push(conflict_msg);
                        continue;
                    }
                    let fb_res = install_modrinth_project_with_base(
                        http,
                        base_url,
                        mgr,
                        instance_id,
                        fallback,
                        None,
                        None,
                        &instance.mc_version,
                        &instance.loader,
                        ContentKind::Mods,
                        true,
                        None,
                        None,
                    )
                    .await;
                    (fallback, fb_res)
                } else {
                    (spec.slug, primary_res)
                }
            }
            other => (spec.slug, other),
        };

        match final_res {
            Ok(outcome) => {
                if outcome.installed_files.is_empty() {
                    report.already_present.push(chosen_slug.to_string());
                } else {
                    report.installed.push(chosen_slug.to_string());
                    for fname in outcome.installed_files {
                        report.installed_filenames.push(fname);
                    }
                    // Reload active mod list from disk so subsequent candidates see this mod and its deps
                    installed_entries = load_installed_mods_async(mgr, instance_id).await?;
                }
            }
            Err(KosterError::ModNotCompatible(_)) => {
                report.skipped_incompatible.push(chosen_slug.to_string());
            }
            Err(err) => {
                warn!(
                    slug = chosen_slug,
                    error = %err,
                    "Failed to install optimization mod; skipping"
                );
                report.skipped_incompatible.push(chosen_slug.to_string());
            }
        }
    }

    let mgr_rec = mgr.clone();
    let inst_rec = instance_id.to_string();
    let report_clone = report.clone();
    tokio::task::spawn_blocking(move || {
        record_optimization_mods_report(&mgr_rec, &inst_rec, &report_clone)
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    info!(
        instance = instance_id,
        installed = report.installed.len(),
        already_present = report.already_present.len(),
        skipped_incompatible = report.skipped_incompatible.len(),
        skipped_conflict = report.skipped_conflict.len(),
        "Finished hardware optimization mods preset"
    );

    Ok(report)
}

/// Installs the `3D Skin Layers` mod (`slug: "3dskinlayers"`, Modrinth ID `zV5r3pPn`)
/// into the instance's `mods/` directory for Fabric, Forge, or NeoForge.
pub async fn install_3d_skin_layers_mod(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<InstallModOutcome> {
    let instance = mgr.get(instance_id)?;
    install_modrinth_project(
        http,
        mgr,
        instance_id,
        "3dskinlayers",
        Some("3D Skin Layers"),
        None,
        &instance.mc_version,
        &instance.loader,
        ContentKind::Mods,
        false,
        None,
        None,
    )
    .await
}

/// Installs `CustomSkinLoader` from Modrinth, initializes an Ely.by-first configuration
/// if `<game_dir>/CustomSkinLoader/CustomSkinLoader.json` does not exist yet, and best-effort
/// adds `3D Skin Layers` when a compatible build exists for the instance's MC/loader version.
pub async fn install_skins_mod_preset(
    http: &HttpClient,
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<InstallModOutcome> {
    let instance = mgr.get(instance_id)?;
    let mut outcome = install_modrinth_project(
        http,
        mgr,
        instance_id,
        "customskinloader",
        Some("CustomSkinLoader"),
        None,
        &instance.mc_version,
        &instance.loader,
        ContentKind::Mods,
        false,
        None,
        None,
    )
    .await?;

    let game_dir = mgr.game_dir(instance_id)?;
    let csl_config_path = game_dir
        .join("CustomSkinLoader")
        .join("CustomSkinLoader.json");

    tokio::task::spawn_blocking(move || -> Result<()> {
        if !csl_config_path.is_file() {
            if let Some(parent) = csl_config_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let default_cfg = json!({
                "enable": true,
                "loadlist": [
                    {
                        "name": "LocalSkin",
                        "type": "LocalSkin"
                    },
                    {
                        "name": "ElyBy",
                        "type": "ElyByAPI"
                    },
                    {
                        "name": "Mojang",
                        "type": "MojangAPI"
                    }
                ]
            });
            write_json_atomic(&csl_config_path, &default_cfg)?;
        }
        Ok(())
    })
    .await
    .map_err(|err| KosterError::Io(std::io::Error::other(err.to_string())))??;

    // Best-effort companion: install 3D Skin Layers if not already present (never fails preset on legacy MC)
    let game_dir_check = game_dir.clone();
    let already_has_3d = tokio::task::spawn_blocking(move || {
        crate::skins::has_3d_skin_layers(&game_dir_check)
    })
    .await
    .unwrap_or(false);

    if !already_has_3d {
        match install_3d_skin_layers_mod(http, mgr, instance_id).await {
            Ok(layers) => {
                for f in layers.installed_files {
                    if !outcome.installed_files.contains(&f) {
                        outcome.installed_files.push(f);
                    }
                }
                for dep in layers.installed_dependencies {
                    if !outcome.installed_dependencies.contains(&dep) {
                        outcome.installed_dependencies.push(dep);
                    }
                }
            }
            Err(err) => {
                warn!(
                    instance = instance_id,
                    mc_version = %instance.mc_version,
                    error = %err,
                    "3D Skin Layers is unavailable for this MC/loader version; continuing with CustomSkinLoader"
                );
            }
        }
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{GpuInfo, GpuKind};
    use crate::minecraft::rules::OsKind;

    fn make_hw(ram_mb: u64, cores: usize, gpu: GpuInfo) -> HardwareProfile {
        HardwareProfile {
            cpu_brand: "Test CPU".to_string(),
            physical_cores: cores / 2,
            logical_cores: cores,
            total_ram_mb: ram_mb,
            available_ram_mb: ram_mb / 2,
            gpus: vec![gpu.clone()],
            primary_gpu: Some(gpu),
            has_hybrid_graphics: false,
            os: OsKind::Linux,
        }
    }

    #[test]
    fn select_optimization_mod_slugs_matches_hardware_and_loader_matrix() {
        let amd_high = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );
        let rtx_high = make_hw(
            16384,
            12,
            GpuInfo {
                name: "NVIDIA GeForce RTX 4070".to_string(),
                vendor: GpuVendor::Nvidia,
                kind: GpuKind::Discrete,
                vram_mb: Some(12288),
            },
        );
        let intel_low = make_hw(
            4096,
            4,
            GpuInfo {
                name: "Intel UHD Graphics 620".to_string(),
                vendor: GpuVendor::Intel,
                kind: GpuKind::Integrated,
                vram_mb: Some(512),
            },
        );

        let fabric = ModLoader::Fabric {
            version: String::new(),
        };
        let forge = ModLoader::Forge {
            version: String::new(),
        };

        // 1. Fabric + High AMD RX 5700 XT
        let slugs_amd: Vec<&str> = select_optimization_mod_slugs(&amd_high, &fabric)
            .into_iter()
            .map(|s| s.slug)
            .collect();
        for expected in [
            "sodium",
            "lithium",
            "ferrite-core",
            "immediatelyfast",
            "entityculling",
            "modernfix",
        ] {
            assert!(slugs_amd.contains(&expected), "Missing {expected}");
        }
        assert!(!slugs_amd.contains(&"nvidium"));
        assert!(!slugs_amd.contains(&"embeddium"));

        // 2. Fabric + NVIDIA RTX 4070 -> includes nvidium
        let slugs_rtx: Vec<&str> = select_optimization_mod_slugs(&rtx_high, &fabric)
            .into_iter()
            .map(|s| s.slug)
            .collect();
        assert!(slugs_rtx.contains(&"nvidium"));

        // 3. Fabric + Low 4GB Intel iGPU -> includes dynamic-fps + moreculling, NO nvidium
        let slugs_low: Vec<&str> = select_optimization_mod_slugs(&intel_low, &fabric)
            .into_iter()
            .map(|s| s.slug)
            .collect();
        assert!(slugs_low.contains(&"dynamic-fps"));
        assert!(slugs_low.contains(&"moreculling"));
        assert!(!slugs_low.contains(&"nvidium"));

        // 4. Forge + NVIDIA RTX 4070 -> embeddium, ferrite-core, modernfix; NO sodium/nvidium
        let slugs_forge: Vec<&str> = select_optimization_mod_slugs(&rtx_high, &forge)
            .into_iter()
            .map(|s| s.slug)
            .collect();
        assert!(slugs_forge.contains(&"embeddium"));
        assert!(slugs_forge.contains(&"ferrite-core"));
        assert!(slugs_forge.contains(&"modernfix"));
        assert!(!slugs_forge.contains(&"sodium"));
        assert!(!slugs_forge.contains(&"nvidium"));
    }

    #[test]
    fn detect_conflicting_renderer_finds_enabled_optifine_and_ignores_disabled() {
        assert_eq!(
            detect_conflicting_renderer(&[
                "lithium.jar".to_string(),
                "OptiFine_1.20.1.jar".to_string(),
            ]),
            Some("OptiFine_1.20.1.jar".to_string())
        );
        assert_eq!(
            detect_conflicting_renderer(&["optifabric-1.13.jar".to_string()]),
            Some("optifabric-1.13.jar".to_string())
        );
        assert_eq!(
            detect_conflicting_renderer(&[
                "OptiFine_1.20.1.jar.disabled".to_string(),
                "optifabric-1.13.jar.disabled".to_string(),
                "lithium.jar".to_string(),
            ]),
            None
        );
    }

    #[tokio::test]
    async fn install_optimization_mods_skips_manual_and_curseforge_duplicates_and_conflicts() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        use sha1::{Digest, Sha1};
        use tempfile::tempdir;

        use crate::config::{MirrorConfig, ProxyConfig};
        use crate::mods::local::record_installed_mod;
        use crate::mods::types::{InstalledModMeta, ModSource};
        use crate::paths::KosterPaths;

        let jar_bytes = b"fake-lithium-jar-bytes".to_vec();
        let jar_sha1 = hex::encode(Sha1::digest(&jar_bytes));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let recorded_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let paths_srv = Arc::clone(&recorded_paths);
        let base_srv = base.clone();
        let jar_srv = jar_bytes.clone();
        let sha1_srv = jar_sha1.clone();

        // Spawn a background thread serving both Case 1 and Case 2 requests cleanly
        let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop_flag);
        listener.set_nonblocking(true).unwrap();

        let server = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0_u8; 8192];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_string();
                        paths_srv.lock().unwrap().push(path.clone());

                        let (status, content_type, body): (&str, &str, Vec<u8>) =
                            if path.starts_with("/files/lithium.jar") {
                                ("200 OK", "application/java-archive", jar_srv.clone())
                            } else if path.starts_with("/v2/project/lithium/version") {
                                let json = serde_json::json!([{
                                    "id": "ver_lith_1",
                                    "project_id": "gvQqBUqZ",
                                    "name": "Lithium 0.14.0",
                                    "version_number": "0.14.0",
                                    "version_type": "release",
                                    "date_published": "2026-01-01T00:00:00Z",
                                    "downloads": 1000,
                                    "game_versions": ["1.21.4"],
                                    "loaders": ["fabric"],
                                    "dependencies": [],
                                    "files": [{
                                        "url": format!("{base_srv}/files/lithium.jar"),
                                        "filename": "lithium-fabric-0.14.0.jar",
                                        "primary": true,
                                        "size": jar_srv.len(),
                                        "hashes": { "sha1": sha1_srv }
                                    }]
                                }])
                                .to_string();
                                ("200 OK", "application/json", json.into_bytes())
                            } else if path.starts_with("/v2/project/") && path.contains("/version") {
                                ("200 OK", "application/json", b"[]".to_vec())
                            } else {
                                ("404 Not Found", "application/json", b"{}".to_vec())
                            };

                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let http = HttpClient::new(&ProxyConfig::None, &MirrorConfig::default()).unwrap();
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        // ---- Case 1: Manual sodium JAR + CurseForge ferritecore -> NO duplicate downloads ----
        let inst1 = mgr
            .create(
                "DupCheck",
                "1.21.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                None,
            )
            .unwrap();
        let mods1 = mgr.game_dir(&inst1.id).unwrap().join("mods");
        // Manual JAR without mods_meta.json
        fs::write(mods1.join("sodium-fabric-0.6.13.jar"), b"manual-sodium").unwrap();
        // CurseForge mod with canonical alias ferritecore <-> ferrite-core
        fs::write(mods1.join("ferritecore-7.1.1-fabric.jar"), b"cf-ferrite").unwrap();
        record_installed_mod(
            &mgr,
            &inst1.id,
            InstalledModMeta {
                filename: "ferritecore-7.1.1-fabric.jar".to_string(),
                name: "FerriteCore (Fabric)".to_string(),
                source: ModSource::CurseForge,
                project_id: Some("459857".to_string()),
                slug: Some("ferritecore-fabric".to_string()),
                version_id: Some("999".to_string()),
                version_number: Some("7.1.1".to_string()),
                installed_by_optimizer: false,
                icon_url: None,
                incompatible_ids: Vec::new(),
            },
        )
        .unwrap();

        let amd_hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );

        let report1 = install_optimization_mods_with_base(&http, &base, &mgr, &inst1.id, &amd_hw)
            .await
            .unwrap();

        assert!(
            report1.already_present.contains(&"sodium".to_string()),
            "Manual sodium JAR must be recognized as already_present: {report1:?}"
        );
        assert!(
            report1.already_present.contains(&"ferrite-core".to_string()),
            "CurseForge ferritecore must be recognized as already_present: {report1:?}"
        );
        assert!(
            report1.installed.contains(&"lithium".to_string()),
            "Missing lithium must be installed: {report1:?}"
        );

        {
            let reqs = recorded_paths.lock().unwrap();
            assert!(
                !reqs.iter().any(|p| p.contains("/sodium/")),
                "Must NOT query or download sodium when already present manually: {reqs:?}"
            );
            assert!(
                !reqs.iter().any(|p| p.contains("/ferrite-core/")),
                "Must NOT query or download ferrite-core when CurseForge ferritecore is present: {reqs:?}"
            );
        }

        // ---- Case 2: Conflicts via conflicts.rs (VulkanMod, Radium, Iris on RTX) ----
        recorded_paths.lock().unwrap().clear();
        let inst2 = mgr
            .create(
                "ConflictCheck",
                "1.21.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                None,
            )
            .unwrap();
        let mods2 = mgr.game_dir(&inst2.id).unwrap().join("mods");
        fs::write(mods2.join("vulkanmod-0.5.jar"), b"vulkan").unwrap();
        fs::write(mods2.join("radium-0.12.jar"), b"radium").unwrap();
        fs::write(mods2.join("iris-fabric-1.8.jar"), b"iris").unwrap();

        let rtx_hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "NVIDIA GeForce RTX 4070".to_string(),
                vendor: GpuVendor::Nvidia,
                kind: GpuKind::Discrete,
                vram_mb: Some(12288),
            },
        );

        let report2 = install_optimization_mods_with_base(&http, &base, &mgr, &inst2.id, &rtx_hw)
            .await
            .unwrap();

        assert!(
            report2
                .skipped_conflict
                .iter()
                .any(|s| s.starts_with("sodium (") && s.to_ascii_lowercase().contains("vulkanmod")),
            "VulkanMod must block sodium: {:?}",
            report2.skipped_conflict
        );
        assert!(
            report2
                .skipped_conflict
                .iter()
                .any(|s| s.starts_with("lithium (") && s.to_ascii_lowercase().contains("radium")),
            "Radium must block lithium: {:?}",
            report2.skipped_conflict
        );
        assert!(
            report2
                .skipped_conflict
                .iter()
                .any(|s| s.starts_with("nvidium (") && s.to_ascii_lowercase().contains("iris")),
            "Iris must block nvidium: {:?}",
            report2.skipped_conflict
        );

        {
            let reqs = recorded_paths.lock().unwrap();
            assert!(!reqs.iter().any(|p| p.contains("/sodium/")));
            assert!(!reqs.iter().any(|p| p.contains("/lithium/")));
            assert!(!reqs.iter().any(|p| p.contains("/nvidium/")));
        }

        stop_flag.store(true, std::sync::atomic::Ordering::SeqCst);
        server.join().unwrap();
    }
}
