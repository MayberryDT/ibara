//! Lightweight pure-Rust hardware profile & live load telemetry sampler.
//!
//! Zero external daemons; sampled lazily with a 2-second cache so status polls
//! stay < 5 ms. GPU and power/thermal probes are strictly best-effort and
//! time-bounded so a missing or wedged GPU driver never stalls control paths.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CACHE_TTL_MS: i64 = 2_000;
const GPU_CMD_TIMEOUT: Duration = Duration::from_millis(800);
const GPU_BACKOFF_MS: i64 = 30_000;

/// Notable local apps checked once on `$PATH` at boot.
const NOTABLE_APPS: &[&str] = &[
    "chromium",
    "brave",
    "firefox",
    "ffmpeg",
    "blender",
    "cargo",
    "rustc",
    "obs",
    "python3",
    "node",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareProfile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_model: Option<String>,
    pub cpu_cores: usize,
    pub ram_total_mib: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_total_mib: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuTelemetry {
    pub name: String,
    pub util_pct: u8,
    pub vram_used_mib: u64,
    pub vram_total_mib: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub cpu_pct: u8,
    pub cpu_cores: usize,
    pub load_1m: f64,
    pub ram_used_mib: u64,
    pub ram_total_mib: u64,
    pub ram_free_mib: u64,
    pub disk_free_gib: u64,
    pub disk_used_pct: u8,
    pub gpu: Option<GpuTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<u32>,
    pub headroom: u8,
    pub sampled_at_ms: i64,
}

impl SystemTelemetry {
    /// One-line headroom summary appended to `computer_status().capabilities`.
    pub fn compact_line(&self) -> String {
        let used_g = (self.ram_used_mib as f64 / 1024.0).round() as u64;
        let total_g = (self.ram_total_mib as f64 / 1024.0).round() as u64;
        let mut parts = vec![
            format!("cpu {}%", self.cpu_pct),
            format!("ram {used_g}/{total_g}G"),
            format!("disk {}G free", self.disk_free_gib),
        ];
        if let Some(gpu) = &self.gpu {
            let v_used = (gpu.vram_used_mib as f64 / 1024.0).round() as u64;
            let v_total = (gpu.vram_total_mib as f64 / 1024.0).round() as u64;
            if v_total > 0 {
                parts.push(format!("gpu {}% ({v_used}/{v_total}G)", gpu.util_pct));
            } else {
                parts.push(format!("gpu {}%", gpu.util_pct));
            }
        }
        if let Some(w) = self.watts {
            parts.push(format!("{w}W"));
        }
        parts.join(" · ")
    }
}

#[derive(Debug, Clone, Copy)]
struct CpuTicks {
    idle: u64,
    total: u64,
}

/// Composite headroom score `0..=100` (higher = more available capacity).
/// Clamps all inputs safely so malformed/zero readings never panic or overflow.
pub fn compute_headroom(
    cpu_pct: u8,
    ram_used_mib: u64,
    ram_total_mib: u64,
    gpu: Option<&GpuTelemetry>,
) -> u8 {
    let cpu_free = 100u8.saturating_sub(cpu_pct.min(100)) as f64;
    let ram_free = if ram_total_mib == 0 {
        50.0
    } else {
        let used_pct = ((ram_used_mib.min(ram_total_mib) as f64 / ram_total_mib as f64) * 100.0).clamp(0.0, 100.0);
        100.0 - used_pct
    };
    let score = if let Some(g) = gpu {
        let gpu_free = 100u8.saturating_sub(g.util_pct.min(100)) as f64;
        let vram_free = if g.vram_total_mib == 0 {
            gpu_free
        } else {
            let v_pct = ((g.vram_used_mib.min(g.vram_total_mib) as f64 / g.vram_total_mib as f64) * 100.0).clamp(0.0, 100.0);
            100.0 - v_pct
        };
        let gpu_headroom = gpu_free.min(vram_free);
        // Weighted blend capped by the tightest bottleneck + small blend.
        let weighted = cpu_free * 0.40 + ram_free * 0.30 + gpu_headroom * 0.30;
        let bottleneck = cpu_free.min(ram_free).min(gpu_headroom);
        weighted * 0.65 + bottleneck * 0.35
    } else {
        let weighted = cpu_free * 0.55 + ram_free * 0.45;
        let bottleneck = cpu_free.min(ram_free);
        weighted * 0.70 + bottleneck * 0.30
    };
    score.round().clamp(0.0, 100.0) as u8
}

pub struct TelemetrySampler {
    hardware: Option<HardwareProfile>,
    last_ticks: Option<CpuTicks>,
    cached: Option<(i64, SystemTelemetry)>,
    nvidia_backoff_until: i64,
    has_nvidia_smi: Option<bool>,
    override_sample: Option<SystemTelemetry>,
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetrySampler {
    pub fn new() -> Self {
        Self {
            hardware: None,
            last_ticks: read_cpu_ticks(),
            cached: None,
            nvidia_backoff_until: 0,
            has_nvidia_smi: None,
            override_sample: None,
        }
    }

    #[cfg(test)]
    pub fn set_override(&mut self, sample: Option<SystemTelemetry>) {
        self.override_sample = sample;
        self.cached = None;
    }

    /// Static hardware profile, probed once and cached.
    pub fn hardware(&mut self, now_ms: i64) -> HardwareProfile {
        if let Some(hw) = &self.hardware {
            return hw.clone();
        }
        let sample = self.sample(now_ms);
        let hw = HardwareProfile {
            cpu_model: read_cpu_model(),
            cpu_cores: sample.cpu_cores,
            ram_total_mib: sample.ram_total_mib,
            gpu_name: sample.gpu.as_ref().map(|g| g.name.clone()),
            vram_total_mib: sample.gpu.as_ref().map(|g| g.vram_total_mib).filter(|&v| v > 0),
            apps: detect_apps(),
        };
        self.hardware = Some(hw.clone());
        hw
    }

    /// Live telemetry, cached for 2 seconds so frequent polls stay cheap.
    pub fn sample(&mut self, now_ms: i64) -> SystemTelemetry {
        if let Some(over) = &self.override_sample {
            let mut s = over.clone();
            s.sampled_at_ms = now_ms;
            s.headroom = compute_headroom(s.cpu_pct, s.ram_used_mib, s.ram_total_mib, s.gpu.as_ref());
            return s;
        }
        if let Some((at, ref cached)) = self.cached
            && now_ms.saturating_sub(at) < CACHE_TTL_MS
        {
            return cached.clone();
        }

        let cpu_cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).max(1);
        let load_1m = read_load_1m();
        let cpu_pct = self.sample_cpu_pct(cpu_cores, load_1m);
        let (ram_total_mib, ram_free_mib) = read_mem_mib();
        let ram_used_mib = ram_total_mib.saturating_sub(ram_free_mib);
        let (disk_free_gib, disk_used_pct) = read_root_disk();
        let gpu = self.probe_gpu(now_ms);
        let watts = gpu.as_ref().and_then(|g| g.watts).or_else(read_host_watts);
        let temp_c = gpu.as_ref().and_then(|g| g.temp_c).or_else(read_host_temp_c);
        let headroom = compute_headroom(cpu_pct, ram_used_mib, ram_total_mib, gpu.as_ref());

        let telemetry = SystemTelemetry {
            cpu_pct,
            cpu_cores,
            load_1m,
            ram_used_mib,
            ram_total_mib,
            ram_free_mib,
            disk_free_gib,
            disk_used_pct,
            gpu,
            watts,
            temp_c,
            headroom,
            sampled_at_ms: now_ms,
        };
        self.cached = Some((now_ms, telemetry.clone()));
        telemetry
    }

    fn sample_cpu_pct(&mut self, cpu_cores: usize, load_1m: f64) -> u8 {
        if let Some(cur) = read_cpu_ticks() {
            let prev = self.last_ticks.replace(cur);
            if let Some(prev) = prev {
                let d_total = cur.total.saturating_sub(prev.total);
                let d_idle = cur.idle.saturating_sub(prev.idle);
                if d_total > 0 {
                    let busy = d_total.saturating_sub(d_idle);
                    return (((busy as f64 / d_total as f64) * 100.0).round().clamp(0.0, 100.0)) as u8;
                }
            }
        }
        ((load_1m / cpu_cores.max(1) as f64) * 100.0).round().clamp(0.0, 100.0) as u8
    }

    fn probe_gpu(&mut self, now_ms: i64) -> Option<GpuTelemetry> {
        // 1. Instant sysfs probe for AMD / Intel GPUs.
        if let Some(sysfs) = probe_drm_sysfs(Path::new("/sys/class/drm")) {
            return Some(sysfs);
        }
        // 2. Time-bounded `nvidia-smi` probe with backoff on timeout/failure.
        if now_ms < self.nvidia_backoff_until {
            return None;
        }
        let has_smi = *self.has_nvidia_smi.get_or_insert_with(|| on_path("nvidia-smi"));
        if !has_smi {
            return None;
        }
        match run_bounded_cmd(
            "nvidia-smi",
            &[
                "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
                "--format=csv,noheader,nounits",
            ],
            GPU_CMD_TIMEOUT,
        ) {
            Some(out) => {
                let parsed = parse_nvidia_smi_csv(&out);
                if parsed.is_none() {
                    self.nvidia_backoff_until = now_ms + GPU_BACKOFF_MS;
                }
                parsed
            }
            None => {
                self.nvidia_backoff_until = now_ms + GPU_BACKOFF_MS;
                None
            }
        }
    }
}

fn on_path(bin: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).any(|dir| {
        let p = dir.join(bin);
        p.is_file()
    })
}

fn detect_apps() -> Vec<String> {
    NOTABLE_APPS.iter().filter(|bin| on_path(bin)).map(|s| (*s).to_string()).collect()
}

fn read_cpu_model() -> Option<String> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("model name") {
            let model = rest.split_once(':')?.1.trim();
            if !model.is_empty() {
                return Some(model.to_string());
            }
        }
    }
    None
}

fn read_cpu_ticks() -> Option<CpuTicks> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_stat_line(text.lines().next()?)
}

fn parse_cpu_stat_line(line: &str) -> Option<CpuTicks> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
    let total: u64 = vals.iter().copied().fold(0u64, u64::saturating_add);
    Some(CpuTicks { idle, total })
}

fn read_load_1m() -> f64 {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| (v * 100.0).round() / 100.0)
        .unwrap_or(0.0)
}

fn read_mem_mib() -> (u64, u64) {
    let Ok(text) = std::fs::read_to_string("/proc/meminfo") else { return (0, 0) };
    let mut total_kb = 0u64;
    let mut avail_kb = None;
    let mut free_kb = 0u64;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("MemTotal:") {
            total_kb = first_u64(v).unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("MemAvailable:") {
            avail_kb = first_u64(v);
        } else if let Some(v) = line.strip_prefix("MemFree:") {
            free_kb = first_u64(v).unwrap_or(0);
        }
    }
    let avail = avail_kb.unwrap_or(free_kb);
    (total_kb / 1024, avail / 1024)
}

fn first_u64(s: &str) -> Option<u64> {
    s.split_whitespace().next()?.parse::<u64>().ok()
}

fn read_root_disk() -> (u64, u8) {
    let d = super::admin::read_disk("/");
    let total = d["total_bytes"].as_u64().unwrap_or(0);
    let avail = d["available_bytes"].as_u64().unwrap_or(0);
    let free_gib = avail / (1024 * 1024 * 1024);
    let used_pct = if total == 0 {
        0
    } else {
        let used = total.saturating_sub(avail);
        ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
    };
    (free_gib, used_pct)
}

/// Best-effort AMD/Intel DRM sysfs probe. Never fails; returns `None` when absent.
fn probe_drm_sysfs(drm_root: &Path) -> Option<GpuTelemetry> {
    let entries = std::fs::read_dir(drm_root).ok()?;
    let mut cards: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let s = name.to_string_lossy();
            s.starts_with("card") && s[4..].chars().all(|c| c.is_ascii_digit())
        })
        .collect();
    cards.sort_by_key(|e| e.file_name());
    for card in cards {
        let dev = card.path().join("device");
        let busy = std::fs::read_to_string(dev.join("gpu_busy_percent"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok());
        let vram_total = std::fs::read_to_string(dev.join("mem_info_vram_total"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| b / (1024 * 1024));
        let vram_used = std::fs::read_to_string(dev.join("mem_info_vram_used"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| b / (1024 * 1024));
        if busy.is_none() && vram_total.is_none() {
            continue;
        }
        let vendor = std::fs::read_to_string(dev.join("vendor")).ok().map(|s| s.trim().to_lowercase());
        let name = std::fs::read_to_string(dev.join("product_name"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| match vendor.as_deref() {
                Some("0x1002") => "AMD GPU".into(),
                Some("0x8086") => "Intel GPU".into(),
                _ => "GPU".into(),
            });
        let (watts, temp_c) = read_device_hwmon(&dev.join("hwmon"));
        return Some(GpuTelemetry {
            name,
            util_pct: busy.unwrap_or(0).min(100),
            vram_used_mib: vram_used.unwrap_or(0),
            vram_total_mib: vram_total.unwrap_or(0),
            watts,
            temp_c,
        });
    }
    None
}

fn read_device_hwmon(hwmon_dir: &Path) -> (Option<u32>, Option<u32>) {
    let Ok(entries) = std::fs::read_dir(hwmon_dir) else { return (None, None) };
    let mut watts = None;
    let mut temp_c = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if watts.is_none() {
            if let Ok(raw) = std::fs::read_to_string(p.join("power1_average"))
                .or_else(|_| std::fs::read_to_string(p.join("power1_input")))
                && let Ok(uw) = raw.trim().parse::<u64>()
            {
                watts = Some((uw / 1_000_000) as u32);
            }
        }
        if temp_c.is_none() {
            if let Ok(raw) = std::fs::read_to_string(p.join("temp1_input"))
                && let Ok(mc) = raw.trim().parse::<i64>()
                && mc > 0
            {
                temp_c = Some((mc / 1000) as u32);
            }
        }
    }
    (watts, temp_c)
}

fn read_host_watts() -> Option<u32> {
    let entries = std::fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(raw) = std::fs::read_to_string(p.join("power1_average"))
            .or_else(|_| std::fs::read_to_string(p.join("power1_input")))
            && let Ok(uw) = raw.trim().parse::<u64>()
            && uw > 0
        {
            return Some((uw / 1_000_000) as u32);
        }
    }
    None
}

fn read_host_temp_c() -> Option<u32> {
    let entries = std::fs::read_dir("/sys/class/thermal").ok()?;
    let mut best: Option<u32> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(entry.path().join("temp"))
            && let Ok(mc) = raw.trim().parse::<i64>()
            && (1_000..=130_000).contains(&mc)
        {
            let c = (mc / 1000) as u32;
            best = Some(best.map_or(c, |b| b.max(c)));
        }
    }
    best
}

/// Run a short read-only probe with a hard wall-clock timeout; kills & reaps on timeout.
fn run_bounded_cmd(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let out = child.wait_with_output().ok()?;
                return String::from_utf8(out.stdout).ok();
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

pub(crate) fn parse_nvidia_smi_csv(output: &str) -> Option<GpuTelemetry> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let cols: Vec<&str> = line.split(',').map(str::trim).collect();
    if cols.len() < 4 {
        return None;
    }
    let name = cols[0].to_string();
    if name.is_empty() {
        return None;
    }
    let util_pct = cols[1].parse::<f64>().ok().map(|v| v.round().clamp(0.0, 100.0) as u8).unwrap_or(0);
    let vram_used_mib = cols[2].parse::<f64>().ok().map(|v| v.max(0.0).round() as u64).unwrap_or(0);
    let vram_total_mib = cols[3].parse::<f64>().ok().map(|v| v.max(0.0).round() as u64).unwrap_or(0);
    let temp_c = cols.get(4).and_then(|s| s.parse::<f64>().ok()).map(|v| v.max(0.0).round() as u32);
    let watts = cols.get(5).and_then(|s| s.parse::<f64>().ok()).map(|v| v.max(0.0).round() as u32);
    Some(GpuTelemetry { name, util_pct, vram_used_mib, vram_total_mib, watts, temp_c })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_sysfs_degrades_to_none_without_error() {
        assert_eq!(probe_drm_sysfs(Path::new("/nonexistent/ibara-drm-path")), None);
    }

    #[test]
    fn slow_probe_command_is_killed_within_timeout() {
        let start = Instant::now();
        let res = run_bounded_cmd("/bin/sleep", &["5"], Duration::from_millis(150));
        let elapsed = start.elapsed();
        assert_eq!(res, None);
        assert!(elapsed < Duration::from_millis(900), "bounded probe took too long: {elapsed:?}");
    }

    #[test]
    fn headroom_clamps_extreme_and_zero_inputs_cleanly() {
        assert_eq!(compute_headroom(0, 0, 0, None), 69);
        assert_eq!(compute_headroom(250, 99999, 1000, None), 0);
        assert_eq!(compute_headroom(0, 0, 65536, None), 100);
        let busy_gpu = GpuTelemetry {
            name: "RTX 4090".into(),
            util_pct: 95,
            vram_used_mib: 22000,
            vram_total_mib: 24576,
            watts: Some(380),
            temp_c: Some(74),
        };
        let score = compute_headroom(10, 4096, 65536, Some(&busy_gpu));
        assert!(score < 60, "saturated GPU must drag headroom down: {score}");
    }

    #[test]
    fn nvidia_smi_csv_parses_valid_and_na_fields() {
        let g = parse_nvidia_smi_csv("NVIDIA GeForce RTX 4090, 64, 9200, 24576, 68, 285.4\n").unwrap();
        assert_eq!(g.name, "NVIDIA GeForce RTX 4090");
        assert_eq!(g.util_pct, 64);
        assert_eq!(g.vram_used_mib, 9200);
        assert_eq!(g.vram_total_mib, 24576);
        assert_eq!(g.temp_c, Some(68));
        assert_eq!(g.watts, Some(285));

        let partial = parse_nvidia_smi_csv("Tesla T4, 10, 500, 15360, [N/A], [N/A]").unwrap();
        assert_eq!(partial.temp_c, None);
        assert_eq!(partial.watts, None);
        assert_eq!(parse_nvidia_smi_csv("broken"), None);
    }
}
