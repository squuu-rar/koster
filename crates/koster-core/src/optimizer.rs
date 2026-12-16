use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::error::{KosterError, Result};
use crate::fs_util::{write_bytes_atomic, write_json_atomic};
use crate::hardware::{GpuKind, HardwareProfile};
use crate::instances::{InstanceConfig, InstanceManager, ModLoader};
use crate::mods::local::remove_mods_by_filenames;
use crate::mods::presets::OptimizationModsReport;
use crate::net::{ExpectedHash, verify_file_hash};

const BACKUP_META_FILE: &str = "optimization_backup.json";
const OPTIONS_BACKUP_FILE: &str = "options.txt.koster.bak";

/// Hardware performance tier derived from [`HardwareProfile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceTier {
    Low,
    Medium,
    High,
    Ultra,
}

impl PerformanceTier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }
}

/// Complete, human-explainable optimization recommendation for an instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizationPlan {
    pub tier: PerformanceTier,
    pub recommended_ram_mb: u32,
    pub recommended_jvm_args: Vec<String>,
    pub prefer_discrete_gpu: bool,
    pub graphics_options: Vec<(String, String)>,
    pub summary_notes: Vec<String>,
}

/// Snapshot persisted before applying an optimization so the user can revert in 1 click.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptimizationBackup {
    pub previous_memory_mb: Option<u32>,
    pub previous_jvm_args: Vec<String>,
    pub previous_prefer_discrete_gpu: bool,
    pub had_options_txt: bool,
    pub generated_options_sha256: Option<String>,
    pub installed_mod_files: Vec<String>,
    #[serde(default)]
    pub applied_tier: Option<String>,
    #[serde(default)]
    pub applied_ram_mb: Option<u32>,
    #[serde(default)]
    pub applied_gc: Option<String>,
    #[serde(default)]
    pub applied_render_distance: Option<String>,
    #[serde(default)]
    pub applied_mc_version: Option<String>,
    #[serde(default)]
    pub applied_loader: Option<String>,
    #[serde(default)]
    pub installed_mod_names: Vec<String>,
    #[serde(default)]
    pub already_present_mods: Vec<String>,
    #[serde(default)]
    pub skipped_conflicts: Vec<String>,
    #[serde(default)]
    pub skipped_incompatible: Vec<String>,
}

impl OptimizationBackup {
    /// Returns `true` when this backup matches the instance's current MC version and mod loader,
    /// meaning re-running optimization is not required.
    pub fn is_up_to_date_for(&self, inst: &InstanceConfig) -> bool {
        let mc_matches = self
            .applied_mc_version
            .as_deref()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(inst.mc_version.trim()));
        let loader_matches = self
            .applied_loader
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case(inst.loader.kind_name()));
        mc_matches && loader_matches
    }
}

/// Estimates the required Java major version from a Minecraft version string.
///
/// Used when building an optimization plan before Mojang's `<version>.json` has been fetched.
pub fn estimate_java_major_for_mc(mc_version: &str) -> u32 {
    let trimmed = mc_version.trim();
    if trimmed.is_empty() {
        return 21;
    }

    if let Some(rest) = trimmed.strip_prefix("1.") {
        let mut nums = rest.split('.');
        let minor: u32 = nums.next().and_then(|s| s.parse().ok()).unwrap_or(21);
        let patch: u32 = nums
            .next()
            .and_then(|s| {
                let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse().ok()
            })
            .unwrap_or(0);

        if minor >= 21 || (minor == 20 && patch >= 5) {
            21
        } else if minor >= 17 {
            17
        } else {
            8
        }
    } else {
        // Post-1.x releases (e.g. Minecraft 26.4 -> Java 25)
        let leading: u32 = trimmed
            .split(['.', '-', 'w'])
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(26);
        if leading >= 26 { 25 } else { 21 }
    }
}

/// Classifies a host [`HardwareProfile`] into a [`PerformanceTier`].
pub fn classify_hardware(hw: &HardwareProfile) -> PerformanceTier {
    if hw.total_ram_mb <= 5120 || hw.logical_cores <= 2 {
        return PerformanceTier::Low;
    }

    let gpu_tier = match &hw.primary_gpu {
        Some(gpu) => match gpu.kind {
            GpuKind::Discrete => {
                let vram = gpu.vram_mb.unwrap_or(8192);
                if vram >= 10240 {
                    PerformanceTier::Ultra
                } else if vram >= 4096 {
                    PerformanceTier::High
                } else {
                    PerformanceTier::Medium
                }
            }
            GpuKind::AppleSilicon => {
                if hw.total_ram_mb > 18432 && hw.logical_cores >= 10 {
                    PerformanceTier::Ultra
                } else {
                    PerformanceTier::High
                }
            }
            GpuKind::Integrated => {
                if hw.total_ram_mb >= 8192 && hw.logical_cores >= 6 {
                    PerformanceTier::Medium
                } else {
                    PerformanceTier::Low
                }
            }
            GpuKind::Unknown => PerformanceTier::Medium,
        },
        None => {
            if hw.total_ram_mb >= 16384 && hw.logical_cores >= 8 {
                PerformanceTier::Medium
            } else {
                PerformanceTier::Low
            }
        }
    };

    let system_cap = if hw.total_ram_mb <= 9216 || hw.logical_cores <= 4 {
        PerformanceTier::Medium
    } else if hw.total_ram_mb <= 18432 || hw.logical_cores < 8 {
        PerformanceTier::High
    } else {
        PerformanceTier::Ultra
    };

    // Ultra-class discrete GPU or 8GB+ discrete GPU with 32GB+ RAM & 12+ threads can reach Ultra
    let boosted_gpu_tier = if gpu_tier == PerformanceTier::High
        && system_cap == PerformanceTier::Ultra
        && hw.logical_cores >= 12
        && hw
            .primary_gpu
            .as_ref()
            .is_some_and(|g| g.kind == GpuKind::Discrete && g.vram_mb.unwrap_or(8192) >= 8192)
    {
        PerformanceTier::Ultra
    } else {
        gpu_tier
    };

    boosted_gpu_tier.min(system_cap)
}

/// Computes safe recommended heap memory (MB), capped strictly at <= 55% of system RAM.
pub fn recommend_ram_mb(total_ram_mb: u64, is_modded: bool) -> u32 {
    let base: u64 = if total_ram_mb <= 5120 {
        if is_modded { 2048 } else { 1536 }
    } else if total_ram_mb <= 9216 {
        if is_modded { 4096 } else { 3072 }
    } else if total_ram_mb <= 18432 {
        if is_modded { 6144 } else { 4096 }
    } else if is_modded {
        8192
    } else {
        6144
    };

    // Never allocate more than 55% of total system RAM
    let max_safe = (total_ram_mb * 55 / 100) / 256 * 256;
    let capped = if max_safe >= 512 {
        base.min(max_safe)
    } else {
        512
    };

    capped.clamp(512, 16384) as u32
}

/// Computes recommended heap memory (MB) taking heavy modpacks (`>= 150` active mods) into account.
///
/// For `>= 150` active mods on systems with `>= 14 GiB` RAM, recommends at least `8192 MB`
/// (8 GiB), while never exceeding 60% of total RAM and always leaving at least 4 GiB for the OS.
pub fn recommend_ram_mb_for_mods(
    total_ram_mb: u64,
    is_modded: bool,
    active_mods_count: usize,
) -> u32 {
    let base = u64::from(recommend_ram_mb(total_ram_mb, is_modded || active_mods_count > 0));
    if active_mods_count >= 150 && total_ram_mb >= 14336 {
        let max_60pct = (total_ram_mb * 60 / 100) / 256 * 256;
        let leave_4gb = total_ram_mb.saturating_sub(4096) / 256 * 256;
        let heavy_cap = max_60pct.min(leave_4gb);
        let boosted = base.max(8192_u64.min(heavy_cap));
        return boosted.clamp(512, 16384) as u32;
    }
    base as u32
}

/// Selects optimal JVM GC flags tailored strictly to Java major version, cores, and RAM.
pub fn recommend_jvm_args(
    required_java_major: u32,
    logical_cores: usize,
    recommended_ram_mb: u32,
) -> Vec<String> {
    if required_java_major >= 25 && logical_cores >= 6 && recommended_ram_mb >= 3072 {
        // Java 25+: Generational ZGC is default and -XX:+ZGenerational was removed (JEP 490)
        vec!["-XX:+UseZGC".to_string()]
    } else if (21..25).contains(&required_java_major)
        && logical_cores >= 6
        && recommended_ram_mb >= 3072
    {
        vec![
            "-XX:+UseZGC".to_string(),
            "-XX:+ZGenerational".to_string(),
        ]
    } else {
        vec![
            "-XX:+UseG1GC".to_string(),
            "-XX:+UnlockExperimentalVMOptions".to_string(),
            "-XX:G1NewSizePercent=20".to_string(),
            "-XX:G1ReservePercent=20".to_string(),
            "-XX:MaxGCPauseMillis=50".to_string(),
            "-XX:G1HeapRegionSize=32M".to_string(),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum McOptionsEra {
    /// Post-1.x versions (e.g. `26.4`) using `graphicsPreset`, `improvedTransparency`, `cloudRange`.
    Modern26Plus,
    /// `1.19.4` – `1.21.x` using `graphicsMode` and boolean `ao`.
    Modern1_19_4To1_21,
    /// `1.16` – `1.19.3` using `graphicsMode` and integer `ao` (`0`/`2`).
    Modern1_16To1_19_3,
    /// `<= 1.15` (e.g. `1.12.2`) using `fancyGraphics` and integer `ao` (`0`/`2`).
    LegacyUpTo1_15,
}

fn detect_mc_options_era(mc_version: &str) -> McOptionsEra {
    let trimmed = mc_version.trim();
    if let Some(rest) = trimmed.strip_prefix("1.") {
        let mut parts = rest.split('.');
        let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(21);
        let patch: u32 = parts
            .next()
            .and_then(|s| {
                let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse().ok()
            })
            .unwrap_or(0);

        if minor <= 15 {
            McOptionsEra::LegacyUpTo1_15
        } else if minor < 19 || (minor == 19 && patch < 4) {
            McOptionsEra::Modern1_16To1_19_3
        } else {
            McOptionsEra::Modern1_19_4To1_21
        }
    } else {
        McOptionsEra::Modern26Plus
    }
}

fn build_graphics_options(tier: PerformanceTier, mc_version: &str) -> Vec<(String, String)> {
    let era = detect_mc_options_era(mc_version);
    let mut opts: Vec<(String, String)> = Vec::new();
    let mut push = |k: &str, v: &str| opts.push((k.to_string(), v.to_string()));

    // Era-specific graphics / AO / clouds keys
    match era {
        McOptionsEra::Modern26Plus => {
            match tier {
                PerformanceTier::Low => {
                    push("graphicsPreset", "\"fast\"");
                    push("improvedTransparency", "false");
                    push("cloudRange", "32");
                    push("ao", "false");
                    push("renderClouds", "\"fast\"");
                }
                PerformanceTier::Medium | PerformanceTier::High => {
                    push("graphicsPreset", "\"fancy\"");
                    push("improvedTransparency", "false");
                    push("cloudRange", "64");
                    push("ao", "true");
                    push("renderClouds", "\"true\"");
                }
                PerformanceTier::Ultra => {
                    push("graphicsPreset", "\"fancy\"");
                    push("improvedTransparency", "false");
                    push("cloudRange", "96");
                    push("ao", "true");
                    push("renderClouds", "\"true\"");
                }
            }
        }
        McOptionsEra::Modern1_19_4To1_21 => {
            if tier == PerformanceTier::Low {
                push("graphicsMode", "0");
                push("ao", "false");
                push("renderClouds", "\"fast\"");
            } else {
                push("graphicsMode", "1");
                push("ao", "true");
                push("renderClouds", "\"true\"");
            }
        }
        McOptionsEra::Modern1_16To1_19_3 => {
            if tier == PerformanceTier::Low {
                push("graphicsMode", "0");
                push("ao", "0");
                push("renderClouds", "\"fast\"");
            } else {
                push("graphicsMode", "1");
                push("ao", "2");
                push("renderClouds", "\"true\"");
            }
        }
        McOptionsEra::LegacyUpTo1_15 => {
            if tier == PerformanceTier::Low {
                push("fancyGraphics", "false");
                push("ao", "0");
            } else {
                push("fancyGraphics", "true");
                push("ao", "2");
            }
        }
    }

    // Tier-specific common rendering keys
    match tier {
        PerformanceTier::Low => {
            push("renderDistance", "8");
            push("simulationDistance", "6");
            push("particles", "1");
            push("entityShadows", "false");
            push("mipmapLevels", "2");
            push("biomeBlendRadius", "1");
            push("entityDistanceScaling", "0.75");
            push("prioritizeChunkUpdates", "0");
            push("enableVsync", "false");
            push("maxFps", "120");
        }
        PerformanceTier::Medium => {
            push("renderDistance", "12");
            push("simulationDistance", "8");
            push("particles", "0");
            push("entityShadows", "true");
            push("mipmapLevels", "4");
            push("biomeBlendRadius", "2");
            push("entityDistanceScaling", "1.0");
            push("prioritizeChunkUpdates", "1");
            push("enableVsync", "false");
            push("maxFps", "160");
        }
        PerformanceTier::High => {
            push("renderDistance", "16");
            push("simulationDistance", "12");
            push("particles", "0");
            push("entityShadows", "true");
            push("mipmapLevels", "4");
            push("biomeBlendRadius", "3");
            push("entityDistanceScaling", "1.0");
            push("prioritizeChunkUpdates", "1");
            push("enableVsync", "false");
            push("maxFps", "240");
        }
        PerformanceTier::Ultra => {
            push("renderDistance", "20");
            push("simulationDistance", "12");
            push("particles", "0");
            push("entityShadows", "true");
            push("mipmapLevels", "4");
            push("biomeBlendRadius", "5");
            push("entityDistanceScaling", "1.25");
            push("prioritizeChunkUpdates", "2");
            push("enableVsync", "false");
            push("maxFps", "260");
        }
    }

    opts
}

/// Builds a complete optimization plan tailored to host hardware, MC version, Java version, and mod state.
pub fn build_optimization_plan(
    hw: &HardwareProfile,
    mc_version: &str,
    required_java_major: u32,
    is_modded: bool,
) -> OptimizationPlan {
    build_optimization_plan_with_mods(hw, mc_version, required_java_major, is_modded, 0)
}

/// Builds a complete optimization plan tailored to host hardware, MC version, Java version,
/// mod loader state, and active mod count (boosting heavy 150+ modpacks to 8 GiB on 14+ GiB hosts).
pub fn build_optimization_plan_with_mods(
    hw: &HardwareProfile,
    mc_version: &str,
    required_java_major: u32,
    is_modded: bool,
    active_mods_count: usize,
) -> OptimizationPlan {
    let tier = classify_hardware(hw);
    let recommended_ram_mb =
        recommend_ram_mb_for_mods(hw.total_ram_mb, is_modded, active_mods_count);
    let recommended_jvm_args =
        recommend_jvm_args(required_java_major, hw.logical_cores, recommended_ram_mb);
    let prefer_discrete_gpu = hw.has_hybrid_graphics;
    let graphics_options = build_graphics_options(tier, mc_version);

    let gc_label = if recommended_jvm_args.iter().any(|a| a == "-XX:+UseZGC") {
        if required_java_major >= 25 {
            "Generational ZGC (Java 25+)"
        } else {
            "Generational ZGC (Java 21)"
        }
    } else {
        "G1GC (тюнинг под низкие паузы)"
    };

    let render_dist = graphics_options
        .iter()
        .find(|(k, _)| k == "renderDistance")
        .map(|(_, v)| v.as_str())
        .unwrap_or("12");

    let ram_note = if active_mods_count >= 150 {
        format!(
            "RAM: {recommended_ram_mb} МБ (из {} МБ системной ОЗУ, тяжёлый модпак: {active_mods_count} модов)",
            hw.total_ram_mb
        )
    } else {
        format!(
            "RAM: {recommended_ram_mb} МБ (из {} МБ системной ОЗУ{})",
            hw.total_ram_mb,
            if is_modded { ", с учётом модов" } else { "" }
        )
    };

    let mut summary_notes = vec![
        format!("Уровень устройства: {}", tier.label()),
        ram_note,
        format!("Сборщик мусора: {gc_label}"),
        format!("Прорисовка: {render_dist} чанков (адаптировано под MC {mc_version})"),
    ];

    if prefer_discrete_gpu {
        summary_notes.push("Включён приоритет дискретной видеокарты (гибридная графика)".to_string());
    }

    OptimizationPlan {
        tier,
        recommended_ram_mb,
        recommended_jvm_args,
        prefer_discrete_gpu,
        graphics_options,
        summary_notes,
    }
}

/// Merges key-value updates into an existing `options.txt`, preserving all unrelated lines verbatim.
pub fn merge_options_txt(existing: &str, updates: &[(String, String)]) -> String {
    let update_map: HashMap<&str, &str> = updates
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let mut applied: HashSet<&str> = HashSet::new();
    let mut lines: Vec<String> = Vec::new();

    for line in existing.lines() {
        if let Some((key, _old_val)) = line.split_once(':')
            && let Some(&new_val) = update_map.get(key)
        {
            lines.push(format!("{key}:{new_val}"));
            applied.insert(key);
            continue;
        }
        lines.push(line.to_string());
    }

    for (key, val) in updates {
        if !applied.contains(key.as_str()) {
            lines.push(format!("{key}:{val}"));
        }
    }

    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn backup_meta_path(mgr: &InstanceManager, instance_id: &str) -> PathBuf {
    mgr.paths().instance_dir(instance_id).join(BACKUP_META_FILE)
}

fn options_backup_path(mgr: &InstanceManager, instance_id: &str) -> PathBuf {
    mgr.paths()
        .instance_dir(instance_id)
        .join(OPTIONS_BACKUP_FILE)
}

/// Returns `true` if a saved optimization backup exists for `instance_id`.
pub fn has_optimization_backup(mgr: &InstanceManager, instance_id: &str) -> bool {
    backup_meta_path(mgr, instance_id).is_file()
}

/// Loads the persisted [`OptimizationBackup`] for `instance_id`, returning `None` if absent or unreadable.
pub fn load_optimization_backup(
    mgr: &InstanceManager,
    instance_id: &str,
) -> Option<OptimizationBackup> {
    let meta_path = backup_meta_path(mgr, instance_id);
    if !meta_path.is_file() {
        return None;
    }
    match fs::read(&meta_path) {
        Ok(bytes) => match serde_json::from_slice::<OptimizationBackup>(&bytes) {
            Ok(backup) => Some(backup),
            Err(err) => {
                warn!(
                    instance = instance_id,
                    error = %err,
                    "Failed to parse optimization_backup.json"
                );
                None
            }
        },
        Err(err) => {
            warn!(
                instance = instance_id,
                error = %err,
                "Failed to read optimization_backup.json"
            );
            None
        }
    }
}

fn short_gc_label(jvm_args: &[String], required_java_major: u32) -> String {
    if jvm_args.iter().any(|a| a == "-XX:+UseZGC") {
        if required_java_major >= 25 {
            "ZGC (Java 25+)".to_string()
        } else {
            "Generational ZGC".to_string()
        }
    } else {
        "G1GC".to_string()
    }
}

fn extract_render_distance(graphics_options: &[(String, String)]) -> Option<String> {
    graphics_options
        .iter()
        .find(|(k, _)| k == "renderDistance")
        .map(|(_, v)| v.clone())
}

/// Applies an [`OptimizationPlan`] to an instance safely and reversibly, creating a one-time backup first.
pub fn apply_optimization_to_instance(
    mgr: &InstanceManager,
    instance_id: &str,
    hw: &HardwareProfile,
) -> Result<(InstanceConfig, OptimizationPlan)> {
    let mut config = mgr.get(instance_id)?;
    let is_modded = !matches!(config.loader, ModLoader::Vanilla);
    let required_java = estimate_java_major_for_mc(&config.mc_version);
    let active_mods_count = crate::mods::list_installed_mods(mgr, instance_id)
        .map(|list| list.into_iter().filter(|e| e.enabled).count())
        .unwrap_or(0);
    let plan = build_optimization_plan_with_mods(
        hw,
        &config.mc_version,
        required_java,
        is_modded,
        active_mods_count,
    );

    let game_dir = mgr.game_dir(instance_id)?;
    fs::create_dir_all(&game_dir)?;
    let options_path = game_dir.join("options.txt");
    let meta_path = backup_meta_path(mgr, instance_id);
    let opts_bak_path = options_backup_path(mgr, instance_id);

    let existing_options = match fs::read_to_string(&options_path) {
        Ok(content) => Some(content),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };

    let had_options_txt = existing_options.is_some();
    let merged_options = merge_options_txt(
        existing_options.as_deref().unwrap_or(""),
        &plan.graphics_options,
    );

    let applied_gc = short_gc_label(&plan.recommended_jvm_args, required_java);
    let applied_render_distance = extract_render_distance(&plan.graphics_options);

    // Never overwrite the original pre-optimization snapshot when re-running optimization;
    // only refresh the `applied_*` metadata fields so `is_up_to_date_for` stays accurate.
    let mut backup = if meta_path.is_file() {
        let bytes = fs::read(&meta_path)?;
        serde_json::from_slice::<OptimizationBackup>(&bytes)?
    } else {
        let generated_options_sha256 = if had_options_txt {
            let original_bytes = fs::read(&options_path)?;
            write_bytes_atomic(&opts_bak_path, &original_bytes)?;
            None
        } else {
            Some(hex::encode(Sha256::digest(merged_options.as_bytes())))
        };

        OptimizationBackup {
            previous_memory_mb: config.memory_mb,
            previous_jvm_args: config.jvm_args.clone(),
            previous_prefer_discrete_gpu: config.prefer_discrete_gpu,
            had_options_txt,
            generated_options_sha256,
            ..OptimizationBackup::default()
        }
    };

    backup.applied_tier = Some(plan.tier.label().to_string());
    backup.applied_ram_mb = Some(plan.recommended_ram_mb);
    backup.applied_gc = Some(applied_gc);
    backup.applied_render_distance = applied_render_distance;
    backup.applied_mc_version = Some(config.mc_version.clone());
    backup.applied_loader = Some(config.loader.kind_name().to_string());
    write_json_atomic(&meta_path, &backup)?;

    write_bytes_atomic(&options_path, merged_options.as_bytes())?;

    config.memory_mb = Some(plan.recommended_ram_mb);
    config.jvm_args = plan.recommended_jvm_args.clone();
    config.prefer_discrete_gpu = plan.prefer_discrete_gpu;
    mgr.update(&config)?;

    info!(
        instance = %config.id,
        tier = plan.tier.label(),
        ram_mb = plan.recommended_ram_mb,
        "Applied hardware optimization to instance"
    );

    Ok((config, plan))
}

fn load_or_init_backup(mgr: &InstanceManager, instance_id: &str) -> Result<OptimizationBackup> {
    let meta_path = backup_meta_path(mgr, instance_id);
    if meta_path.is_file() {
        let bytes = fs::read(&meta_path)?;
        return Ok(serde_json::from_slice::<OptimizationBackup>(&bytes)?);
    }

    let config = mgr.get(instance_id)?;
    let options_path = mgr.game_dir(instance_id)?.join("options.txt");
    let had_options_txt = options_path.is_file();
    if had_options_txt {
        let original_bytes = fs::read(&options_path)?;
        write_bytes_atomic(&options_backup_path(mgr, instance_id), &original_bytes)?;
    }

    Ok(OptimizationBackup {
        previous_memory_mb: config.memory_mb,
        previous_jvm_args: config.jvm_args,
        previous_prefer_discrete_gpu: config.prefer_discrete_gpu,
        had_options_txt,
        applied_mc_version: Some(config.mc_version),
        applied_loader: Some(config.loader.kind_name().to_string()),
        ..OptimizationBackup::default()
    })
}

fn push_unique_ci(target: &mut Vec<String>, item: &str) {
    if !target.iter().any(|existing| existing.eq_ignore_ascii_case(item)) {
        target.push(item.to_string());
    }
}

/// Persists the complete [`OptimizationModsReport`] (filenames, mod names, already-present,
/// skipped conflicts, skipped incompatible) into `optimization_backup.json` without duplicates.
pub fn record_optimization_mods_report(
    mgr: &InstanceManager,
    instance_id: &str,
    report: &OptimizationModsReport,
) -> Result<()> {
    let meta_path = backup_meta_path(mgr, instance_id);
    let mut backup = load_or_init_backup(mgr, instance_id)?;

    for fname in &report.installed_filenames {
        if !backup.installed_mod_files.iter().any(|f| f == fname) {
            backup.installed_mod_files.push(fname.clone());
        }
    }
    for name in &report.installed {
        push_unique_ci(&mut backup.installed_mod_names, name);
    }

    // Keep already-present mods distinct from mods installed by the optimizer itself
    let mut already_present = Vec::new();
    for item in &report.already_present {
        if !backup
            .installed_mod_names
            .iter()
            .any(|inst| inst.eq_ignore_ascii_case(item))
        {
            push_unique_ci(&mut already_present, item);
        }
    }
    backup.already_present_mods = already_present;

    let mut skipped_conflicts = Vec::new();
    for item in &report.skipped_conflict {
        push_unique_ci(&mut skipped_conflicts, item);
    }
    backup.skipped_conflicts = skipped_conflicts;

    let mut skipped_incompatible = Vec::new();
    for item in &report.skipped_incompatible {
        push_unique_ci(&mut skipped_incompatible, item);
    }
    backup.skipped_incompatible = skipped_incompatible;

    write_json_atomic(&meta_path, &backup)
}

/// Records filenames of FPS optimization mods in `optimization_backup.json` so 1-click revert removes them cleanly.
pub fn record_optimizer_installed_mods(
    mgr: &InstanceManager,
    instance_id: &str,
    filenames: &[String],
) -> Result<()> {
    if filenames.is_empty() {
        return Ok(());
    }

    let meta_path = backup_meta_path(mgr, instance_id);
    let mut backup = load_or_init_backup(mgr, instance_id)?;

    for fname in filenames {
        if !backup.installed_mod_files.iter().any(|f| f == fname) {
            backup.installed_mod_files.push(fname.clone());
        }
    }

    write_json_atomic(&meta_path, &backup)
}

/// Reverts an instance's `options.txt`, `memory_mb`, `jvm_args`, `prefer_discrete_gpu`,
/// and any optimization mods back to the pre-optimization backup.
pub fn revert_optimization_for_instance(
    mgr: &InstanceManager,
    instance_id: &str,
) -> Result<InstanceConfig> {
    let meta_path = backup_meta_path(mgr, instance_id);
    if !meta_path.is_file() {
        return Err(KosterError::InvalidConfig(
            "Резервная копия оптимизации не найдена".to_string(),
        ));
    }

    let backup_bytes = fs::read(&meta_path)?;
    let backup: OptimizationBackup = serde_json::from_slice(&backup_bytes)?;

    let game_dir = mgr.game_dir(instance_id)?;
    let options_path = game_dir.join("options.txt");
    let opts_bak_path = options_backup_path(mgr, instance_id);

    if backup.had_options_txt {
        if opts_bak_path.is_file() {
            let original_bytes = fs::read(&opts_bak_path)?;
            write_bytes_atomic(&options_path, &original_bytes)?;
        }
    } else if options_path.is_file() {
        // Delete generated options.txt ONLY if the player has not modified it since generation
        let untouched = backup
            .generated_options_sha256
            .as_deref()
            .and_then(|sha| verify_file_hash(&options_path, &ExpectedHash::sha256(sha)).ok())
            .unwrap_or(false);
        if untouched {
            let _ = fs::remove_file(&options_path);
        } else {
            warn!(
                instance = instance_id,
                "Preserving options.txt during revert because player modified it after optimization"
            );
        }
    }

    if !backup.installed_mod_files.is_empty() {
        let _ = remove_mods_by_filenames(mgr, instance_id, &backup.installed_mod_files)?;
    }

    let mut config = mgr.get(instance_id)?;
    config.memory_mb = backup.previous_memory_mb;
    config.jvm_args = backup.previous_jvm_args;
    config.prefer_discrete_gpu = backup.previous_prefer_discrete_gpu;
    mgr.update(&config)?;

    let _ = fs::remove_file(&meta_path);
    let _ = fs::remove_file(&opts_bak_path);

    info!(instance = %config.id, "Reverted hardware optimization backup");
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{GpuInfo, GpuVendor};
    use crate::minecraft::rules::OsKind;
    use crate::paths::KosterPaths;
    use tempfile::tempdir;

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
    fn classify_and_plan_cover_all_tiers_java_versions_and_mc_eras() {
        let low_hw = make_hw(
            4096,
            4,
            GpuInfo {
                name: "Intel UHD Graphics 620".to_string(),
                vendor: GpuVendor::Intel,
                kind: GpuKind::Integrated,
                vram_mb: Some(512),
            },
        );
        let medium_hw = make_hw(
            8192,
            6,
            GpuInfo {
                name: "NVIDIA GeForce GTX 1650".to_string(),
                vendor: GpuVendor::Nvidia,
                kind: GpuKind::Discrete,
                vram_mb: Some(4096),
            },
        );
        let high_hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );
        let ultra_hw = make_hw(
            32768,
            16,
            GpuInfo {
                name: "NVIDIA GeForce RTX 4080".to_string(),
                vendor: GpuVendor::Nvidia,
                kind: GpuKind::Discrete,
                vram_mb: Some(16384),
            },
        );

        assert_eq!(classify_hardware(&low_hw), PerformanceTier::Low);
        assert_eq!(classify_hardware(&medium_hw), PerformanceTier::Medium);
        assert_eq!(classify_hardware(&high_hw), PerformanceTier::High);
        assert_eq!(classify_hardware(&ultra_hw), PerformanceTier::Ultra);

        // Java 25 (MC 26.4): MUST have -XX:+UseZGC and MUST NOT have removed -XX:+ZGenerational
        let plan_26 = build_optimization_plan(&high_hw, "26.4", 25, false);
        assert_eq!(plan_26.tier, PerformanceTier::High);
        assert_eq!(plan_26.recommended_ram_mb, 4096);
        assert!(plan_26.recommended_jvm_args.contains(&"-XX:+UseZGC".to_string()));
        assert!(
            !plan_26
                .recommended_jvm_args
                .contains(&"-XX:+ZGenerational".to_string())
        );
        assert!(
            plan_26
                .graphics_options
                .contains(&("graphicsPreset".to_string(), "\"fancy\"".to_string()))
        );

        // Java 21 (MC 1.21.4 modded): MUST have BOTH -XX:+UseZGC and -XX:+ZGenerational
        let plan_21 = build_optimization_plan(&high_hw, "1.21.4", 21, true);
        assert_eq!(plan_21.recommended_ram_mb, 6144);
        assert!(plan_21.recommended_jvm_args.contains(&"-XX:+UseZGC".to_string()));
        assert!(
            plan_21
                .recommended_jvm_args
                .contains(&"-XX:+ZGenerational".to_string())
        );
        assert!(
            plan_21
                .graphics_options
                .contains(&("graphicsMode".to_string(), "1".to_string()))
        );

        // Java 8 & 17 (MC 1.12.2 / 1.18): MUST use G1GC and fancyGraphics for 1.12.2
        let plan_8 = build_optimization_plan(&ultra_hw, "1.12.2", 8, true);
        assert_eq!(plan_8.recommended_ram_mb, 8192);
        assert!(plan_8.recommended_jvm_args.contains(&"-XX:+UseG1GC".to_string()));
        assert!(
            plan_8
                .graphics_options
                .contains(&("fancyGraphics".to_string(), "true".to_string()))
        );

        let plan_17 = build_optimization_plan(&medium_hw, "1.20.1", 17, false);
        assert!(plan_17.recommended_jvm_args.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn apply_and_revert_optimization_preserves_keybinds_and_restores_state() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let created = mgr
            .create(
                "OptTest",
                "26.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                Some(2048),
            )
            .unwrap();
        let mut initial = created.clone();
        initial.jvm_args = vec!["-Dcustom.flag=1".to_string()];
        mgr.update(&initial).unwrap();

        let options_path = mgr.game_dir(&created.id).unwrap().join("options.txt");
        let original_options = "\
version:4600
lang:ru_ru
key_key.jump:key.keyboard.space
renderDistance:4
soundCategory_master:0.5
";
        fs::write(&options_path, original_options).unwrap();

        let hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );

        let (optimized, plan) = apply_optimization_to_instance(&mgr, &created.id, &hw).unwrap();
        assert!(has_optimization_backup(&mgr, &created.id));
        assert_eq!(optimized.memory_mb, Some(plan.recommended_ram_mb));
        assert_eq!(optimized.jvm_args, plan.recommended_jvm_args);

        let updated_options = fs::read_to_string(&options_path).unwrap();
        assert!(updated_options.contains("key_key.jump:key.keyboard.space"));
        assert!(updated_options.contains("lang:ru_ru"));
        assert!(updated_options.contains("soundCategory_master:0.5"));
        assert!(updated_options.contains("renderDistance:16"));
        assert!(updated_options.contains("graphicsPreset:\"fancy\""));

        // Re-applying optimization must NOT overwrite original backup
        let _ = apply_optimization_to_instance(&mgr, &created.id, &hw).unwrap();

        // Revert must restore exact original options.txt, memory_mb, and jvm_args
        let reverted = revert_optimization_for_instance(&mgr, &created.id).unwrap();
        assert!(!has_optimization_backup(&mgr, &created.id));
        assert_eq!(reverted.memory_mb, Some(2048));
        assert_eq!(reverted.jvm_args, vec!["-Dcustom.flag=1".to_string()]);
        assert_eq!(fs::read_to_string(&options_path).unwrap(), original_options);
    }

    #[test]
    fn revert_handles_generated_options_untouched_and_player_modified_with_mod_cleanup() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );

        // Case 1: had_options_txt == false, player never modified options.txt -> file is removed
        let inst_a = mgr
            .create("Untouched", "1.21.4", ModLoader::Vanilla, None)
            .unwrap();
        let options_a = mgr.game_dir(&inst_a.id).unwrap().join("options.txt");
        assert!(!options_a.exists());

        apply_optimization_to_instance(&mgr, &inst_a.id, &hw).unwrap();
        assert!(options_a.is_file());

        revert_optimization_for_instance(&mgr, &inst_a.id).unwrap();
        assert!(!options_a.exists(), "Untouched generated options.txt must be deleted on revert");

        // Case 2: had_options_txt == false, player modified options.txt -> options.txt kept,
        // optimizer mods removed, user's own mod preserved!
        let inst_b = mgr
            .create(
                "ModifiedByPlayer",
                "1.21.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                None,
            )
            .unwrap();
        let game_b = mgr.game_dir(&inst_b.id).unwrap();
        let options_b = game_b.join("options.txt");
        let mods_dir = game_b.join("mods");

        apply_optimization_to_instance(&mgr, &inst_b.id, &hw).unwrap();

        // Simulate optimizer installing sodium + user adding my_custom_mod.jar
        fs::write(mods_dir.join("sodium-0.6.0.jar"), b"opt-mod").unwrap();
        fs::write(mods_dir.join("my_custom_mod.jar"), b"user-mod").unwrap();
        record_optimizer_installed_mods(&mgr, &inst_b.id, &["sodium-0.6.0.jar".to_string()])
            .unwrap();

        // Simulate player running the game and editing options.txt (adding keybind)
        let mut modified = fs::read_to_string(&options_b).unwrap();
        modified.push_str("lang:ru_ru\nkey_key.jump:key.keyboard.space\n");
        fs::write(&options_b, &modified).unwrap();

        let reverted_b = revert_optimization_for_instance(&mgr, &inst_b.id).unwrap();
        assert_eq!(reverted_b.memory_mb, None);
        assert!(reverted_b.jvm_args.is_empty());
        assert!(
            options_b.is_file(),
            "Player-modified options.txt must NOT be deleted on revert"
        );
        assert!(
            fs::read_to_string(&options_b)
                .unwrap()
                .contains("key_key.jump:key.keyboard.space")
        );
        assert!(!mods_dir.join("sodium-0.6.0.jar").exists());
        assert!(mods_dir.join("my_custom_mod.jar").is_file());
    }

    #[test]
    fn backup_report_roundtrip_dedup_and_up_to_date_checks() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_base_dirs().unwrap();
        let mgr = InstanceManager::new(paths);

        let hw = make_hw(
            16384,
            12,
            GpuInfo {
                name: "AMD Radeon RX 5700 XT".to_string(),
                vendor: GpuVendor::Amd,
                kind: GpuKind::Discrete,
                vram_mb: Some(8192),
            },
        );

        let mut inst = mgr
            .create(
                "ReportTest",
                "1.21.4",
                ModLoader::Fabric {
                    version: String::new(),
                },
                None,
            )
            .unwrap();

        assert!(load_optimization_backup(&mgr, &inst.id).is_none());

        let (updated, _plan) = apply_optimization_to_instance(&mgr, &inst.id, &hw).unwrap();
        inst = updated;

        let report = OptimizationModsReport {
            installed: vec!["sodium".to_string(), "lithium".to_string()],
            already_present: vec!["ferrite-core".to_string()],
            skipped_conflict: vec!["nvidium (конфликт с Iris Shaders)".to_string()],
            skipped_incompatible: vec!["modernfix".to_string()],
            installed_filenames: vec![
                "sodium-0.6.13.jar".to_string(),
                "lithium-0.14.0.jar".to_string(),
            ],
        };

        // Call twice to verify idempotent deduplication
        record_optimization_mods_report(&mgr, &inst.id, &report).unwrap();
        record_optimization_mods_report(&mgr, &inst.id, &report).unwrap();

        let backup = load_optimization_backup(&mgr, &inst.id).unwrap();
        assert_eq!(backup.applied_tier.as_deref(), Some("High"));
        assert_eq!(backup.applied_ram_mb, Some(6144));
        assert_eq!(backup.applied_render_distance.as_deref(), Some("16"));
        assert!(backup.applied_gc.as_deref().is_some_and(|g| g.contains("ZGC")));
        assert_eq!(backup.installed_mod_names, vec!["sodium", "lithium"]);
        assert_eq!(backup.already_present_mods, vec!["ferrite-core"]);
        assert_eq!(
            backup.skipped_conflicts,
            vec!["nvidium (конфликт с Iris Shaders)"]
        );
        assert_eq!(backup.skipped_incompatible, vec!["modernfix"]);
        assert_eq!(backup.installed_mod_files.len(), 2);

        // Up-to-date check: unchanged instance -> true
        assert!(backup.is_up_to_date_for(&inst));

        // Changing MC version -> false
        let mut changed_mc = inst.clone();
        changed_mc.mc_version = "26.4".to_string();
        assert!(!backup.is_up_to_date_for(&changed_mc));

        // Changing mod loader -> false
        let mut changed_loader = inst.clone();
        changed_loader.loader = ModLoader::NeoForge {
            version: String::new(),
        };
        assert!(!backup.is_up_to_date_for(&changed_loader));
    }

    #[test]
    fn recommend_ram_boosts_heavy_modpacks_safely() {
        // 16 GiB RAM: normal modded gets 6144 MB, 150+ mods gets boosted to 8192 MB (<= 60% and >= 4 GiB OS reserve)
        assert_eq!(recommend_ram_mb_for_mods(16384, true, 40), 6144);
        assert_eq!(recommend_ram_mb_for_mods(16384, true, 150), 8192);
        assert_eq!(recommend_ram_mb_for_mods(16384, true, 503), 8192);

        // 14 GiB RAM (14336 MB): 60% is 8448 MB, leaving 4 GiB is 10240 MB -> safely gets 8192 MB
        assert_eq!(recommend_ram_mb_for_mods(14336, true, 200), 8192);

        // 12 GiB RAM (< 14 GiB): stays within standard 55% safe cap (6144 MB)
        assert_eq!(recommend_ram_mb_for_mods(12288, true, 200), 6144);

        // 32 GiB RAM: already 8192 MB
        assert_eq!(recommend_ram_mb_for_mods(32768, true, 300), 8192);
    }
}
