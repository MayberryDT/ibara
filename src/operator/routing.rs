//! Capability, admission-ceiling, and headroom-aware fleet routing.
//!
//! Shared by `mcp_route` (`computer_begin` auto-selection and `computer_status({recommend})`)
//! and single-computer `Controller::status_tool({recommend})`.

use crate::contract::{ExcludedComputer, Lane, PreferMode, Recommendation, RequireSpec};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub computer_id: String,
    pub name: String,
    pub state: String,
    pub agents_allowed: bool,
    pub tags: Vec<String>,
    pub t3_environment_id: Option<String>,
    pub system: Option<Value>,
    pub lanes: Option<Value>,
}

impl Candidate {
    /// Extract a `Candidate` from a `ComputerSummary` JSON object (and optional `agents_allowed`).
    pub fn from_summary_json(summary: &Value, agents_allowed: bool) -> Option<Self> {
        let computer_id = summary.get("id").and_then(Value::as_str)?.to_string();
        let name = summary.get("name").and_then(Value::as_str).unwrap_or(&computer_id).to_string();
        let state = summary.get("state").and_then(Value::as_str).unwrap_or("unknown").to_string();
        let tags = summary
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let t3_environment_id = summary
            .get("t3_environment_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let system = summary.get("system").filter(|v| v.is_object()).cloned();
        let lanes = summary.get("lanes").filter(|v| v.is_object()).cloned();
        Some(Self {
            computer_id,
            name,
            state,
            agents_allowed,
            tags,
            t3_environment_id,
            system,
            lanes,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExclusionKind {
    Capability,
    Busy,
}

#[derive(Debug, Clone)]
pub struct RoutingDecision {
    pub recommended: Vec<Recommendation>,
    pub excluded: Vec<ExcludedComputer>,
    /// `"CAPABILITY_UNAVAILABLE"` if no machine had the required static capability / enabled lane,
    /// otherwise `"BUSY"`.
    pub refusal_code: &'static str,
}

pub fn evaluate(
    candidates: &[Candidate],
    lane: Lane,
    require: Option<&RequireSpec>,
    prefer: PreferMode,
    tie_key: &str,
) -> RoutingDecision {
    let mut eligible: Vec<(Recommendation, Vec<u8>)> = Vec::new();
    let mut excluded: Vec<ExcludedComputer> = Vec::new();
    let mut any_capable = false;

    for c in candidates {
        match check_candidate(c, lane, require) {
            Ok((headroom, reason)) => {
                any_capable = true;
                let tie = Sha256::digest(format!("{tie_key}:{}", c.computer_id).as_bytes()).to_vec();
                eligible.push((
                    Recommendation {
                        computer_id: c.computer_id.clone(),
                        name: c.name.clone(),
                        t3_environment_id: c.t3_environment_id.clone(),
                        state: c.state.clone(),
                        lane,
                        headroom,
                        tags: c.tags.clone(),
                        system: c.system.clone(),
                        reason,
                    },
                    tie,
                ));
            }
            Err((kind, reason)) => {
                if kind == ExclusionKind::Busy {
                    any_capable = true;
                }
                excluded.push(ExcludedComputer {
                    computer_id: c.computer_id.clone(),
                    name: c.name.clone(),
                    reason,
                });
            }
        }
    }

    match prefer {
        PreferMode::Spread => eligible.sort_by(|a, b| a.1.cmp(&b.1)),
        PreferMode::LeastLoaded => eligible.sort_by(|a, b| b.0.headroom.cmp(&a.0.headroom).then_with(|| a.1.cmp(&b.1))),
    }

    let recommended = eligible.into_iter().map(|(r, _)| r).collect();
    let refusal_code = if any_capable { "BUSY" } else { "CAPABILITY_UNAVAILABLE" };
    RoutingDecision { recommended, excluded, refusal_code }
}

fn check_candidate(c: &Candidate, lane: Lane, require: Option<&RequireSpec>) -> Result<(u8, String), (ExclusionKind, String)> {
    if !c.agents_allowed {
        return Err((ExclusionKind::Capability, "agent access denied".into()));
    }

    // 1. Static capability requirements first so missing GPU/tag never reports BUSY.
    if let Some(req) = require {
        for tag in &req.tags {
            let want = tag.trim().to_ascii_lowercase();
            if !c.tags.iter().any(|t| t == &want) {
                return Err((ExclusionKind::Capability, format!("missing tag \"{want}\"")));
            }
        }
        if req.gpu == Some(true) {
            let has_gpu = c.system.as_ref().and_then(|s| s.get("gpu")).is_some_and(|g| g.is_object());
            if !has_gpu {
                return Err((ExclusionKind::Capability, "no GPU detected".into()));
            }
        }
        if let Some(min_vram_gib) = req.min_vram_gib
            && min_vram_gib > 0
        {
            let vram_mib = c
                .system
                .as_ref()
                .and_then(|s| s.pointer("/gpu/vram_total_mib"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if vram_mib < min_vram_gib.saturating_mul(1024) {
                return Err((
                    ExclusionKind::Capability,
                    format!("VRAM {} GiB < required {} GiB", vram_mib / 1024, min_vram_gib),
                ));
            }
        }
        if let Some(min_ram_gib) = req.min_ram_gib
            && min_ram_gib > 0
        {
            let ram_mib = c
                .system
                .as_ref()
                .and_then(|s| s.get("ram_total_mib"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if ram_mib < min_ram_gib.saturating_mul(1024) {
                return Err((
                    ExclusionKind::Capability,
                    format!("RAM {} GiB < required {} GiB", ram_mib / 1024, min_ram_gib),
                ));
            }
        }
    }

    // 2. Lane capability & availability.
    match lane {
        Lane::Desktop => {
            if c.state != "ready" {
                return Err((ExclusionKind::Busy, format!("desktop state is {}", c.state)));
            }
        }
        Lane::Compute => {
            let comp = c.lanes.as_ref().and_then(|l| l.get("compute"));
            let enabled = comp.and_then(|v| v.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
            if !enabled {
                return Err((ExclusionKind::Capability, "compute lane disabled (max_compute_jobs = 0)".into()));
            }
            if comp.and_then(|v| v.get("paused")).and_then(Value::as_bool).unwrap_or(false) {
                return Err((ExclusionKind::Busy, "agents paused".into()));
            }
            let active = comp.and_then(|v| v.get("active")).and_then(Value::as_u64).unwrap_or(0);
            let max = comp.and_then(|v| v.get("max")).and_then(Value::as_u64).unwrap_or(0);
            let avail = comp.and_then(|v| v.get("available")).and_then(Value::as_u64).unwrap_or(max.saturating_sub(active));
            if avail == 0 {
                return Err((ExclusionKind::Busy, format!("compute slots full ({active}/{max})")));
            }
        }
    }

    // 3. Admission ceilings from live telemetry + computer caps.
    if let Some(sys) = &c.system {
        let caps = c.lanes.as_ref().and_then(|l| l.get("caps"));
        let max_cpu = caps.and_then(|v| v.get("max_cpu_pct")).and_then(Value::as_u64).unwrap_or(85);
        let min_ram_gib = caps.and_then(|v| v.get("min_free_ram_gib")).and_then(Value::as_u64).unwrap_or(2);
        let max_watts = caps.and_then(|v| v.get("max_watts")).and_then(Value::as_u64).unwrap_or(0);

        if let Some(cpu) = sys.get("cpu_pct").and_then(Value::as_u64)
            && cpu > max_cpu
        {
            return Err((ExclusionKind::Busy, format!("CPU {cpu}% > {max_cpu}% cap")));
        }
        if min_ram_gib > 0
            && let Some(free_mib) = sys.get("ram_free_mib").and_then(Value::as_u64)
            && free_mib < min_ram_gib.saturating_mul(1024)
        {
            return Err((
                ExclusionKind::Busy,
                format!("free RAM {:.1} GiB < {min_ram_gib} GiB minimum", free_mib as f64 / 1024.0),
            ));
        }
        if max_watts > 0
            && let Some(watts) = sys.get("watts").and_then(Value::as_u64)
            && watts > max_watts
        {
            return Err((ExclusionKind::Busy, format!("{watts}W > {max_watts}W power cap")));
        }
    }

    let headroom = c
        .system
        .as_ref()
        .and_then(|s| s.get("headroom"))
        .and_then(Value::as_u64)
        .map(|h| h.min(100) as u8)
        .unwrap_or(50);

    let reason = build_reason(c, lane, headroom);
    Ok((headroom, reason))
}

fn build_reason(c: &Candidate, lane: Lane, headroom: u8) -> String {
    let mut parts = vec![format!("headroom {headroom}%")];
    if let Some(sys) = &c.system {
        if let Some(cpu) = sys.get("cpu_pct").and_then(Value::as_u64) {
            parts.push(format!("cpu {cpu}%"));
        }
        if let Some(free_mib) = sys.get("ram_free_mib").and_then(Value::as_u64) {
            parts.push(format!("{:.0} GiB RAM free", free_mib as f64 / 1024.0));
        }
        if let Some(w) = sys.get("watts").and_then(Value::as_u64) {
            parts.push(format!("{w}W"));
        }
    }
    if lane == Lane::Compute
        && let Some(comp) = c.lanes.as_ref().and_then(|l| l.get("compute"))
    {
        let active = comp.get("active").and_then(Value::as_u64).unwrap_or(0);
        let max = comp.get("max").and_then(Value::as_u64).unwrap_or(0);
        parts.push(format!("compute {active}/{max}"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[allow(clippy::too_many_arguments)]
    fn cand(
        id: &str,
        name: &str,
        tags: &[&str],
        headroom: u8,
        cpu: u64,
        free_ram_gib: u64,
        watts: Option<u64>,
        gpu_vram_gib: Option<u64>,
        max_watts: u64,
        max_compute: u64,
    ) -> Candidate {
        let gpu = gpu_vram_gib.map(|v| json!({ "name": "RTX 4090", "util_pct": 10, "vram_used_mib": 1024, "vram_total_mib": v * 1024 }));
        Candidate {
            computer_id: id.into(),
            name: name.into(),
            state: "ready".into(),
            agents_allowed: true,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            t3_environment_id: Some(format!("env_{id}")),
            system: Some(json!({
                "cpu_pct": cpu,
                "ram_total_mib": 65536,
                "ram_free_mib": free_ram_gib * 1024,
                "gpu": gpu,
                "watts": watts,
                "headroom": headroom,
            })),
            lanes: Some(json!({
                "desktop": { "state": "free" },
                "compute": { "enabled": max_compute > 0, "active": 0, "max": max_compute, "available": max_compute, "paused": false },
                "caps": { "max_cpu_pct": 85, "min_free_ram_gib": 2, "max_watts": max_watts }
            })),
        }
    }

    #[test]
    fn missing_required_tag_returns_capability_unavailable_never_falls_back() {
        let fleet = vec![
            cand("cmp_1", "Tater1", &["browser", "qa"], 90, 10, 12, None, None, 0, 2),
            cand("cmp_2", "Tater2", &["code"], 85, 15, 24, None, None, 0, 4),
        ];
        let req = RequireSpec { tags: vec!["gpu".into()], ..Default::default() };
        let res = evaluate(&fleet, Lane::Desktop, Some(&req), PreferMode::LeastLoaded, "req1");
        assert!(res.recommended.is_empty());
        assert_eq!(res.refusal_code, "CAPABILITY_UNAVAILABLE");
        assert_eq!(res.excluded.len(), 2);
        assert!(res.excluded[0].reason.contains("gpu"));
    }

    #[test]
    fn admission_ceilings_exclude_over_watts_over_cpu_and_low_ram() {
        let fleet = vec![
            cand("cmp_hot", "RenderRig", &["gpu"], 70, 40, 32, Some(520), Some(24), 500, 4),
            cand("cmp_cpu", "BusyBox", &["gpu"], 30, 92, 32, Some(200), Some(24), 500, 4),
            cand("cmp_ram", "LowRam", &["gpu"], 60, 20, 1, Some(150), Some(24), 500, 4),
            cand("cmp_ok", "CoolRig", &["gpu"], 82, 18, 40, Some(180), Some(24), 500, 4),
        ];
        let req = RequireSpec { tags: vec!["gpu".into()], gpu: Some(true), min_vram_gib: Some(16), min_ram_gib: None };
        let res = evaluate(&fleet, Lane::Compute, Some(&req), PreferMode::LeastLoaded, "req2");
        assert_eq!(res.recommended.len(), 1);
        assert_eq!(res.recommended[0].computer_id, "cmp_ok");
        assert_eq!(res.recommended[0].t3_environment_id.as_deref(), Some("env_cmp_ok"));
        assert_eq!(res.excluded.len(), 3);
        assert!(res.excluded.iter().any(|e| e.computer_id == "cmp_hot" && e.reason.contains("520W > 500W")));
        assert!(res.excluded.iter().any(|e| e.computer_id == "cmp_cpu" && e.reason.contains("92% > 85%")));
        assert!(res.excluded.iter().any(|e| e.computer_id == "cmp_ram" && e.reason.contains("free RAM")));
    }

    #[test]
    fn least_loaded_picks_highest_headroom_and_compute_disabled_is_capability_refusal() {
        let fleet = vec![
            cand("cmp_a", "BoxA", &["code"], 45, 50, 16, None, None, 0, 4),
            cand("cmp_b", "BoxB", &["code"], 88, 12, 48, None, None, 0, 4),
        ];
        let res = evaluate(&fleet, Lane::Compute, None, PreferMode::LeastLoaded, "req3");
        assert_eq!(res.recommended[0].computer_id, "cmp_b");
        assert_eq!(res.recommended[1].computer_id, "cmp_a");

        let no_comp = vec![cand("cmp_c", "Personal", &["browser"], 95, 5, 16, None, None, 0, 0)];
        let res2 = evaluate(&no_comp, Lane::Compute, None, PreferMode::LeastLoaded, "req4");
        assert!(res2.recommended.is_empty());
        assert_eq!(res2.refusal_code, "CAPABILITY_UNAVAILABLE");
    }
}
