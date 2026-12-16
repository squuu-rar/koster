use serde::{Deserialize, Serialize};
use sysinfo::{CpuRefreshKind, Gpus, MemoryRefreshKind, RefreshKind, System};
use tracing::debug;

use crate::minecraft::rules::OsKind;

/// Major GPU silicon vendors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Unknown,
}

impl GpuVendor {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
            Self::Apple => "Apple",
            Self::Unknown => "Unknown",
        }
    }
}

/// GPU form factor / integration category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuKind {
    Discrete,
    Integrated,
    AppleSilicon,
    Unknown,
}

/// Information about a single detected GPU adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: GpuVendor,
    pub kind: GpuKind,
    pub vram_mb: Option<u64>,
}

/// Snapshot of host hardware used for smart optimization recommendations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub cpu_brand: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub gpus: Vec<GpuInfo>,
    pub primary_gpu: Option<GpuInfo>,
    pub has_hybrid_graphics: bool,
    pub os: OsKind,
}

/// Classifies a vendor string or PCI vendor ID into [`GpuVendor`].
pub fn parse_gpu_vendor(vendor_hint: &str, model_hint: &str) -> GpuVendor {
    let combined = format!("{vendor_hint} {model_hint}").to_ascii_lowercase();
    if combined.contains("nvidia") || combined.contains("geforce") || combined.contains("0x10de") {
        GpuVendor::Nvidia
    } else if combined.contains("amd")
        || combined.contains("ati")
        || combined.contains("radeon")
        || combined.contains("advanced micro devices")
        || combined.contains("0x1002")
    {
        GpuVendor::Amd
    } else if combined.contains("intel") || combined.contains("0x8086") {
        GpuVendor::Intel
    } else if combined.contains("apple") {
        GpuVendor::Apple
    } else {
        GpuVendor::Unknown
    }
}

/// Classifies whether a GPU is discrete, integrated, or Apple Silicon.
pub fn classify_gpu_kind(
    vendor: GpuVendor,
    name: &str,
    vram_mb: Option<u64>,
    os: OsKind,
) -> GpuKind {
    let lower = name.to_ascii_lowercase();

    if vendor == GpuVendor::Apple || (os == OsKind::Osx && lower.contains("apple m")) {
        return GpuKind::AppleSilicon;
    }

    let explicit_discrete = [
        "rtx",
        "gtx",
        "geforce",
        "quadro",
        "titan",
        "radeon rx",
        "radeon pro",
        "radeon vii",
        "firepro",
        "arc a",
        "arc b",
        "arc pro",
        "vega 56",
        "vega 64",
        "rx 4",
        "rx 5",
        "rx 6",
        "rx 7",
        "rx 8",
        "rx 9",
        "navi",
        "tesla",
    ];
    if explicit_discrete.iter().any(|m| lower.contains(m)) {
        return GpuKind::Discrete;
    }

    let explicit_integrated = [
        "uhd graphics",
        "hd graphics",
        "iris",
        "intel graphics",
        "vega 3",
        "vega 6",
        "vega 7",
        "vega 8",
        "vega 9",
        "vega 10",
        "vega 11",
        "radeon(tm) graphics",
        "cezanne",
        "renoir",
        "barcelo",
        "rembrandt",
        "phoenix",
        "hawk point",
        "raphael",
        "granite ridge",
        "mendocino",
        "picasso",
        "raven",
        "lucien",
        "strix",
    ];
    if explicit_integrated.iter().any(|m| lower.contains(m)) {
        return GpuKind::Integrated;
    }

    if vendor == GpuVendor::Nvidia {
        return GpuKind::Discrete;
    }

    if vendor == GpuVendor::Intel {
        return if vram_mb.is_some_and(|v| v >= 4096) {
            GpuKind::Discrete
        } else {
            GpuKind::Integrated
        };
    }

    if let Some(vram) = vram_mb {
        return if vram >= 2048 {
            GpuKind::Discrete
        } else {
            GpuKind::Integrated
        };
    }

    if vendor == GpuVendor::Amd && lower.contains("radeon graphics") {
        return GpuKind::Integrated;
    }

    GpuKind::Unknown
}

fn format_gpu_name(vendor_raw: Option<&str>, model_raw: Option<&str>, vendor: GpuVendor) -> String {
    let model = model_raw.map(str::trim).filter(|s| !s.is_empty());
    let vendor_str = vendor_raw.map(str::trim).filter(|s| !s.is_empty());

    match (vendor_str, model) {
        (Some(v), Some(m)) => {
            let m_low = m.to_ascii_lowercase();
            let v_low = v.to_ascii_lowercase();
            if m_low.contains(&v_low)
                || m_low.contains(&vendor.display_name().to_ascii_lowercase())
            {
                m.to_string()
            } else {
                format!("{} {m}", vendor.display_name())
            }
        }
        (None, Some(m)) => {
            if vendor != GpuVendor::Unknown
                && !m
                    .to_ascii_lowercase()
                    .contains(&vendor.display_name().to_ascii_lowercase())
            {
                format!("{} {m}", vendor.display_name())
            } else {
                m.to_string()
            }
        }
        (Some(v), None) => v.to_string(),
        (None, None) => format!("{} GPU", vendor.display_name()),
    }
}

/// Selects the highest-priority primary GPU: Discrete > AppleSilicon > Integrated > Unknown.
pub fn select_primary_gpu(gpus: &[GpuInfo]) -> Option<GpuInfo> {
    fn rank(kind: GpuKind) -> u8 {
        match kind {
            GpuKind::Discrete => 3,
            GpuKind::AppleSilicon => 2,
            GpuKind::Integrated => 1,
            GpuKind::Unknown => 0,
        }
    }

    gpus.iter()
        .max_by_key(|g| (rank(g.kind), g.vram_mb.unwrap_or(0)))
        .cloned()
}

/// Detects host CPU, RAM, and GPU hardware characteristics cross-platform.
pub fn detect_hardware() -> HardwareProfile {
    let os = OsKind::current();

    let refresh = RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::everything())
        .with_memory(MemoryRefreshKind::everything());

    let (cpu_brand, logical_cores, total_ram_mb, available_ram_mb) =
        match System::new_with_specifics(refresh) {
            Ok(sys) => {
                let logical = sys.cpus().len().max(
                    std::thread::available_parallelism()
                        .map(usize::from)
                        .unwrap_or(1),
                );
                let brand = sys
                    .cpus()
                    .first()
                    .map(|c| c.brand().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Unknown CPU".to_string());
                let total_mb = sys.total_memory() / (1024 * 1024);
                let avail_mb = sys.available_memory() / (1024 * 1024);
                (brand, logical, total_mb, avail_mb)
            }
            Err(_) => {
                let logical = std::thread::available_parallelism()
                    .map(usize::from)
                    .unwrap_or(1);
                ("Unknown CPU".to_string(), logical, 8192, 4096)
            }
        };

    let physical_cores = System::physical_core_count()
        .ok()
        .filter(|&n| n > 0)
        .unwrap_or(logical_cores);

    let gpus = detect_gpus(os);
    let has_hybrid_graphics = gpus.iter().any(|g| g.kind == GpuKind::Discrete)
        && gpus.iter().any(|g| g.kind == GpuKind::Integrated);
    let primary_gpu = select_primary_gpu(&gpus);

    debug!(
        cpu = %cpu_brand,
        physical_cores,
        logical_cores,
        total_ram_mb,
        gpu_count = gpus.len(),
        has_hybrid_graphics,
        "Detected host hardware profile"
    );

    HardwareProfile {
        cpu_brand,
        physical_cores,
        logical_cores,
        total_ram_mb,
        available_ram_mb,
        gpus,
        primary_gpu,
        has_hybrid_graphics,
        os,
    }
}

fn detect_gpus(os: OsKind) -> Vec<GpuInfo> {
    let mut gpus_with_pci: Vec<(GpuInfo, Option<String>)> = Vec::new();

    if let Ok(sys_gpus) = Gpus::new_with_refreshed_list() {
        for gpu in &sys_gpus {
            let vendor_raw = gpu.vendor();
            let model_raw = gpu.model();
            let pci_str = gpu.pci().to_string();
            let is_apple_pci = pci_str == "ffffffff:ff:ff.255";

            let vendor = if is_apple_pci {
                GpuVendor::Apple
            } else {
                parse_gpu_vendor(vendor_raw.unwrap_or(""), model_raw.unwrap_or(""))
            };
            let name = format_gpu_name(vendor_raw, model_raw, vendor);
            let vram_mb = gpu
                .total_memory()
                .filter(|&bytes| bytes > 0)
                .map(|bytes| bytes / (1024 * 1024));
            let kind = if is_apple_pci {
                GpuKind::AppleSilicon
            } else {
                classify_gpu_kind(vendor, &name, vram_mb, os)
            };

            let pci_opt = if is_apple_pci { None } else { Some(pci_str) };
            gpus_with_pci.push((
                GpuInfo {
                    name,
                    vendor,
                    kind,
                    vram_mb,
                },
                pci_opt,
            ));
        }
    }

    #[cfg(target_os = "linux")]
    enrich_or_fallback_linux_gpus(&mut gpus_with_pci, os);

    #[allow(unused_mut)]
    let mut gpus: Vec<GpuInfo> = gpus_with_pci.into_iter().map(|(g, _)| g).collect();

    #[cfg(target_os = "macos")]
    fallback_macos_gpus(&mut gpus, os);

    #[cfg(target_os = "windows")]
    fallback_windows_gpus(&mut gpus, os);

    gpus
}

#[cfg(target_os = "linux")]
fn read_sysfs_vram_mb(path: &std::path::Path) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&b| b > 0)
        .map(|b| b / (1024 * 1024))
}

#[cfg(target_os = "linux")]
fn enrich_or_fallback_linux_gpus(gpus: &mut Vec<(GpuInfo, Option<String>)>, os: OsKind) {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    let mut sysfs_cards: Vec<(GpuVendor, Option<u64>)> = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !fname.starts_with("card") || fname.contains('-') {
                continue;
            }
            let dev_dir = entry.path().join("device");
            let Ok(vendor_hex) = fs::read_to_string(dev_dir.join("vendor")) else {
                continue;
            };
            let vendor = parse_gpu_vendor(vendor_hex.trim(), "");
            let vram_mb = read_sysfs_vram_mb(&dev_dir.join("mem_info_vram_total"));
            sysfs_cards.push((vendor, vram_mb));
        }
    }

    // If sysinfo already found GPUs, first match exact PCI slot in sysfs, then fall back to vendor match
    if !gpus.is_empty() {
        for (gpu, pci_opt) in gpus.iter_mut() {
            if gpu.vram_mb.is_none() {
                let exact_vram = pci_opt.as_deref().and_then(|pci_str| {
                    let path = Path::new("/sys/bus/pci/devices")
                        .join(pci_str)
                        .join("mem_info_vram_total");
                    read_sysfs_vram_mb(&path)
                });

                let vram = exact_vram.or_else(|| {
                    sysfs_cards
                        .iter()
                        .find(|(v, mem)| *v == gpu.vendor && mem.is_some())
                        .and_then(|(_, mem)| *mem)
                });

                if let Some(mb) = vram {
                    gpu.vram_mb = Some(mb);
                    if gpu.kind == GpuKind::Unknown {
                        gpu.kind = classify_gpu_kind(gpu.vendor, &gpu.name, gpu.vram_mb, os);
                    }
                }
            }
        }
        return;
    }

    // Fallback 1: parse `lspci -mm` for VGA / 3D / Display controllers
    let mut lspci_cmd = Command::new("lspci");
    crate::fs_util::strip_appimage_env_from_std(&mut lspci_cmd);
    if let Ok(output) = lspci_cmd.arg("-mm").output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let lower = line.to_ascii_lowercase();
            if !(lower.contains("vga compatible controller")
                || lower.contains("3d controller")
                || lower.contains("display controller"))
            {
                continue;
            }
            let quoted = extract_quoted_fields(line);
            if quoted.len() >= 3 {
                let vendor = parse_gpu_vendor(&quoted[1], &quoted[2]);
                let name = format_gpu_name(Some(&quoted[1]), Some(&quoted[2]), vendor);
                let vram_mb = sysfs_cards
                    .iter()
                    .find(|(v, mem)| *v == vendor && mem.is_some())
                    .and_then(|(_, mem)| *mem);
                let kind = classify_gpu_kind(vendor, &name, vram_mb, os);
                gpus.push((
                    GpuInfo {
                        name,
                        vendor,
                        kind,
                        vram_mb,
                    },
                    None,
                ));
            }
        }
    }

    // Fallback 2: raw sysfs DRM cards if `lspci` was unavailable
    if gpus.is_empty() {
        for (vendor, vram_mb) in sysfs_cards {
            let name = format!("{} GPU", vendor.display_name());
            let kind = classify_gpu_kind(vendor, &name, vram_mb, os);
            gpus.push((
                GpuInfo {
                    name,
                    vendor,
                    kind,
                    vram_mb,
                },
                None,
            ));
        }
    }
}

#[cfg(target_os = "linux")]
fn extract_quoted_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut in_quotes = false;
    let mut current = String::new();

    for ch in line.chars() {
        if ch == '"' {
            if in_quotes {
                fields.push(std::mem::take(&mut current));
                in_quotes = false;
            } else {
                in_quotes = true;
            }
        } else if in_quotes {
            current.push(ch);
        }
    }

    fields
}

#[cfg(target_os = "macos")]
fn fallback_macos_gpus(gpus: &mut Vec<GpuInfo>, os: OsKind) {
    use std::process::Command;

    if !gpus.is_empty() {
        return;
    }

    if let Ok(output) = Command::new("system_profiler")
        .arg("SPDisplaysDataType")
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            if let Some(model) = line.trim().strip_prefix("Chipset Model:") {
                let name = model.trim().to_string();
                let vendor = parse_gpu_vendor("", &name);
                let kind = classify_gpu_kind(vendor, &name, None, os);
                gpus.push(GpuInfo {
                    name,
                    vendor,
                    kind,
                    vram_mb: None,
                });
            }
        }
    }

    if gpus.is_empty() && cfg!(target_arch = "aarch64") {
        gpus.push(GpuInfo {
            name: "Apple Silicon GPU".to_string(),
            vendor: GpuVendor::Apple,
            kind: GpuKind::AppleSilicon,
            vram_mb: None,
        });
    }
}

#[cfg(target_os = "windows")]
fn fallback_windows_gpus(gpus: &mut Vec<GpuInfo>, os: OsKind) {
    use std::process::Command;

    if !gpus.is_empty() {
        return;
    }

    #[derive(Deserialize)]
    struct WinGpuRow {
        #[serde(rename = "Name")]
        name: Option<String>,
        #[serde(rename = "AdapterRAM")]
        adapter_ram: Option<u64>,
    }

    let script =
        "Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM | ConvertTo-Json";
    if let Ok(output) = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
        && output.status.success()
    {
        let rows: Vec<WinGpuRow> =
            if let Ok(list) = serde_json::from_slice::<Vec<WinGpuRow>>(&output.stdout) {
                list
            } else if let Ok(single) = serde_json::from_slice::<WinGpuRow>(&output.stdout) {
                vec![single]
            } else {
                Vec::new()
            };

        for row in rows {
            if let Some(name) = row.name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                let vendor = parse_gpu_vendor("", &name);
                let vram_mb = row
                    .adapter_ram
                    .filter(|&b| b > 0)
                    .map(|b| b / (1024 * 1024));
                let kind = classify_gpu_kind(vendor, &name, vram_mb, os);
                gpus.push(GpuInfo {
                    name,
                    vendor,
                    kind,
                    vram_mb,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_classification_distinguishes_discrete_integrated_and_apple() {
        assert_eq!(
            classify_gpu_kind(
                GpuVendor::Amd,
                "AMD Radeon RX 5700 XT",
                Some(8192),
                OsKind::Linux
            ),
            GpuKind::Discrete
        );
        assert_eq!(
            classify_gpu_kind(
                GpuVendor::Nvidia,
                "NVIDIA GeForce RTX 4070",
                Some(12288),
                OsKind::Windows
            ),
            GpuKind::Discrete
        );
        assert_eq!(
            classify_gpu_kind(
                GpuVendor::Intel,
                "Intel UHD Graphics 620",
                Some(512),
                OsKind::Linux
            ),
            GpuKind::Integrated
        );
        assert_eq!(
            classify_gpu_kind(GpuVendor::Apple, "Apple M3 Pro", None, OsKind::Osx),
            GpuKind::AppleSilicon
        );
    }

    #[test]
    fn primary_gpu_prefers_discrete_over_integrated() {
        let igpu = GpuInfo {
            name: "Intel UHD Graphics".to_string(),
            vendor: GpuVendor::Intel,
            kind: GpuKind::Integrated,
            vram_mb: Some(512),
        };
        let dgpu = GpuInfo {
            name: "NVIDIA GeForce RTX 4060".to_string(),
            vendor: GpuVendor::Nvidia,
            kind: GpuKind::Discrete,
            vram_mb: Some(8192),
        };
        let primary = select_primary_gpu(&[igpu, dgpu.clone()]).unwrap();
        assert_eq!(primary, dgpu);
    }
}
