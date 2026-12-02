use chrono::{DateTime, Utc};
use harness_store::{probe_storage_drives, DriveInfo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vram_total_mb: u64,
    pub vram_used_mb: u64,
    pub vram_free_mb: u64,
    pub driver_version: String,
    pub backend: String,
    #[serde(default)]
    pub utilization_pct: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareReport {
    pub os: String,
    pub arch: String,
    pub cpu_cores: usize,
    pub system_ram_mb: u64,
    pub gpus: Vec<GpuInfo>,
    pub primary_vram_mb: u64,
    pub drives: Vec<DriveInfo>,
    pub probed_at: DateTime<Utc>,
}

pub fn probe_hardware() -> HardwareReport {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let system_ram_mb = probe_system_ram_mb();
    let gpus = probe_gpus();
    let primary_vram_mb = gpus.iter().map(|g| g.vram_total_mb).max().unwrap_or(0);
    let drives = probe_storage_drives();

    HardwareReport {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu_cores,
        system_ram_mb,
        gpus,
        primary_vram_mb,
        drives,
        probed_at: Utc::now(),
    }
}

#[cfg(windows)]
fn probe_system_ram_mb() -> u64 {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 {
        status.ull_total_phys / (1024 * 1024)
    } else {
        0
    }
}

#[cfg(target_os = "linux")]
fn probe_system_ram_mb() -> u64 {
    if let Ok(raw) = std::fs::read_to_string("/proc/meminfo") {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        return kb / 1024;
                    }
                }
            }
        }
    }
    0
}

#[cfg(target_os = "macos")]
fn probe_system_ram_mb() -> u64 {
    if let Ok(out) = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Ok(bytes) = s.parse::<u64>() {
                return bytes / (1024 * 1024);
            }
        }
    }
    0
}

pub(crate) fn configure_no_window_std(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

pub(crate) fn configure_no_window_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Fast live GPU probe for real-time VRAM & GPU utilization telemetry.
pub fn probe_live_gpus() -> Vec<GpuInfo> {
    probe_gpus()
}

/// Parses macOS `vm_stat` output to estimate active + wired + compressed unified memory in MB.
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
pub(crate) fn parse_macos_vm_stat_used_mb(text: &str) -> Option<u64> {
    let mut page_size: u64 = 16_384;
    let mut active_pages: Option<u64> = None;
    let mut wired_pages: Option<u64> = None;
    let mut compressed_pages: Option<u64> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some(idx) = line.find("page size of ") {
            let rest = &line[idx + "page size of ".len()..];
            if let Some(num_str) = rest.split_whitespace().next() {
                if let Ok(ps) = num_str.parse::<u64>() {
                    if ps > 0 {
                        page_size = ps;
                    }
                }
            }
            continue;
        }
        let parse_val = |prefix: &str| -> Option<u64> {
            let rest = line.strip_prefix(prefix)?;
            let token = rest.trim().trim_end_matches('.').replace(',', "");
            token.parse::<u64>().ok()
        };
        if let Some(v) = parse_val("Pages active:") {
            active_pages = Some(v);
        } else if let Some(v) = parse_val("Pages wired down:") {
            wired_pages = Some(v);
        } else if let Some(v) = parse_val("Pages occupied by compressor:") {
            compressed_pages = Some(v);
        }
    }

    if active_pages.is_none() && wired_pages.is_none() && compressed_pages.is_none() {
        return None;
    }
    let total_pages = active_pages.unwrap_or(0)
        + wired_pages.unwrap_or(0)
        + compressed_pages.unwrap_or(0);
    Some(total_pages.saturating_mul(page_size) / (1024 * 1024))
}

fn probe_gpus() -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    let mut smi_cmd = std::process::Command::new("nvidia-smi");
    smi_cmd.args([
        "--query-gpu=name,memory.total,memory.used,memory.free,driver_version,utilization.gpu",
        "--format=csv,noheader,nounits",
    ]);
    configure_no_window_std(&mut smi_cmd);
    if let Ok(out) = smi_cmd.output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let cols: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                if cols.len() >= 5 {
                    let utilization_pct = cols
                        .get(5)
                        .and_then(|s| s.parse::<u16>().ok())
                        .map(|v| v.min(100) as u8);
                    gpus.push(GpuInfo {
                        name: cols[0].to_string(),
                        vram_total_mb: cols[1].parse().unwrap_or(0),
                        vram_used_mb: cols[2].parse().unwrap_or(0),
                        vram_free_mb: cols[3].parse().unwrap_or(0),
                        driver_version: cols[4].to_string(),
                        backend: "CUDA".to_string(),
                        utilization_pct,
                    });
                }
            }
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if gpus.is_empty() {
        let ram = probe_system_ram_mb();
        if ram > 0 {
            let vram_total_mb = (ram * 75) / 100;
            let vram_used_mb = std::process::Command::new("vm_stat")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    let text = String::from_utf8_lossy(&o.stdout);
                    parse_macos_vm_stat_used_mb(&text)
                })
                .map(|u| u.min(vram_total_mb))
                .unwrap_or(0);
            gpus.push(GpuInfo {
                name: "Apple Silicon Unified Memory".to_string(),
                vram_total_mb,
                vram_used_mb,
                vram_free_mb: vram_total_mb.saturating_sub(vram_used_mb),
                driver_version: "Metal".to_string(),
                backend: "Metal".to_string(),
                utilization_pct: None,
            });
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    if gpus.is_empty() {
        if let Ok(out) = std::process::Command::new("system_profiler")
            .args(["SPDisplaysDataType"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                gpus.extend(parse_macos_spdisplays_gpus(&text));
            }
        }
    }

    #[cfg(target_os = "linux")]
    if gpus.is_empty() {
        gpus.extend(probe_linux_drm_gpus());
    }

    gpus
}

/// Parses `system_profiler SPDisplaysDataType` output into `GpuInfo` entries (used on Intel Macs).
#[cfg(any(all(target_os = "macos", target_arch = "x86_64"), test))]
pub(crate) fn parse_macos_spdisplays_gpus(text: &str) -> Vec<GpuInfo> {
    let mut gpus: Vec<GpuInfo> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_vram_mb: u64 = 0;

    let flush_current = |gpus: &mut Vec<GpuInfo>, name_opt: &mut Option<String>, vram_mb: &mut u64| {
        if let Some(name) = name_opt.take() {
            let lower = name.to_ascii_lowercase();
            let vendor = if lower.contains("radeon") || lower.contains("amd") {
                "AMD"
            } else if lower.contains("intel") {
                "Intel"
            } else if lower.contains("nvidia") || lower.contains("geforce") || lower.contains("quadro") {
                "NVIDIA"
            } else {
                "Apple"
            };
            gpus.push(GpuInfo {
                name,
                vram_total_mb: *vram_mb,
                vram_used_mb: 0,
                vram_free_mb: *vram_mb,
                driver_version: vendor.to_string(),
                backend: "Metal".to_string(),
                utilization_pct: None,
            });
        }
        *vram_mb = 0;
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("Chipset Model:") {
            flush_current(&mut gpus, &mut current_name, &mut current_vram_mb);
            let name = rest.trim().to_string();
            if !name.is_empty() {
                current_name = Some(name);
            }
        } else if current_name.is_some()
            && (line.starts_with("VRAM (Total):") || line.starts_with("VRAM (Dynamic, Max):"))
        {
            if let Some((_, val_part)) = line.split_once(':') {
                let mb = parse_vram_size_to_mb(val_part);
                if mb > current_vram_mb {
                    current_vram_mb = mb;
                }
            }
        }
    }
    flush_current(&mut gpus, &mut current_name, &mut current_vram_mb);
    gpus
}

#[cfg(any(all(target_os = "macos", target_arch = "x86_64"), test))]
fn parse_vram_size_to_mb(raw: &str) -> u64 {
    let mut tokens = raw.split_whitespace();
    let Some(num_str) = tokens.next() else {
        return 0;
    };
    let clean_num = num_str.replace(',', "");
    let Ok(val) = clean_num.parse::<f64>() else {
        return 0;
    };
    let unit = tokens.next().unwrap_or("").to_ascii_uppercase();
    if unit.starts_with("GB") {
        (val * 1024.0).round() as u64
    } else if unit.starts_with("MB") {
        val.round() as u64
    } else if unit.starts_with("KB") {
        (val / 1024.0).round() as u64
    } else {
        val.round() as u64
    }
}

#[cfg(target_os = "linux")]
fn probe_linux_drm_gpus() -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return gpus;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.starts_with("card") || fname.contains('-') {
            continue;
        }
        let dev_dir = entry.path().join("device");
        let vram_path = dev_dir.join("mem_info_vram_total");
        let Ok(vram_raw) = std::fs::read_to_string(&vram_path) else {
            continue;
        };
        let Ok(vram_bytes) = vram_raw.trim().parse::<u64>() else {
            continue;
        };
        if vram_bytes == 0 {
            continue;
        }
        let vram_total_mb = vram_bytes / (1024 * 1024);
        let vram_used_mb = std::fs::read_to_string(dev_dir.join("mem_info_vram_used"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| b / (1024 * 1024))
            .unwrap_or(0);
        let vendor_hex = std::fs::read_to_string(dev_dir.join("vendor"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let (vendor_name, backend) = match vendor_hex.as_str() {
            "0x1002" => ("AMD Radeon", "Vulkan/ROCm"),
            "0x8086" => ("Intel Graphics", "Vulkan"),
            "0x10de" => ("NVIDIA", "Vulkan/CUDA"),
            _ => ("Linux DRM GPU", "Vulkan"),
        };
        let name = std::fs::read_to_string(dev_dir.join("product_name"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{vendor_name} ({fname})"));
        gpus.push(GpuInfo {
            name,
            vram_total_mb,
            vram_used_mb,
            vram_free_mb: vram_total_mb.saturating_sub(vram_used_mb),
            driver_version: vendor_name.to_string(),
            backend: backend.to_string(),
            utilization_pct: None,
        });
    }
    gpus
}
