//! Failure-first tests for Phase 1: Live Hardware & Load Telemetry.
//! Failure cases:
//! 1. Missing GPU / unreadable sysfs fails status or emits bogus non-null GPU fields.
//! 2. Slow GPU probe blocks operator_status or computer_status instead of timing out cleanly.
//! 3. operator_status, op_health, and computer_status omit `system` / `hardware` / headroom summary.

use super::*;

#[test]
fn operator_status_health_and_computer_status_expose_live_system_telemetry() {
    run(async {
        let rig = rig(false);
        let c = &rig.controller;

        let op_status = c.operator_call("vesper", operator_action(c, "status")).await.unwrap();
        let sys = op_status.get("system").expect("operator_status must include `system` telemetry");
        assert!(sys["cpu_cores"].as_u64().unwrap_or(0) >= 1, "cpu_cores missing: {sys}");
        assert!(sys["cpu_pct"].as_u64().unwrap_or(999) <= 100, "cpu_pct out of range: {sys}");
        assert!(sys["ram_total_mib"].as_u64().unwrap_or(0) > 0, "ram_total_mib missing: {sys}");
        assert!(sys["headroom"].as_u64().unwrap_or(999) <= 100, "headroom out of range: {sys}");
        assert!(sys["sampled_at_ms"].as_i64().unwrap_or(0) > 0, "sampled_at_ms missing: {sys}");

        let hw = op_status.get("hardware").expect("operator_status must include `hardware` profile");
        assert!(hw["cpu_cores"].as_u64().unwrap_or(0) >= 1, "hardware.cpu_cores missing: {hw}");
        assert!(hw["ram_total_mib"].as_u64().unwrap_or(0) > 0, "hardware.ram_total_mib missing: {hw}");

        let health = c.operator_call("vesper", operator_action(c, "health")).await.unwrap();
        assert!(health.get("system").is_some(), "op_health must include `system`: {health}");
        assert!(health.get("memory").is_some(), "op_health must preserve legacy `memory`: {health}");
        assert!(health.get("load").is_some(), "op_health must preserve legacy `load`: {health}");

        let cs = call(c, "computer_status", json!({})).await;
        assert_eq!(cs["status"], "ok", "{cs}");
        let comp = &cs["result"]["computers"][0];
        assert!(comp.get("system").is_some(), "computer_status must include `system`: {comp}");
        assert!(comp.get("lanes").is_some(), "computer_status must include `lanes`: {comp}");
        let env: crate::contract::Envelope = serde_json::from_value(cs.clone()).unwrap();
        let rendered = crate::contract::render_text(&env);
        assert!(rendered.contains("cpu ") && rendered.contains("ram "), "rendered computer_status must include compact headroom line: {rendered}");
    });
}
