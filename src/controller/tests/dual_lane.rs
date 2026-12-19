//! Failure-first tests for Phases 2 & 3:
//! - Phase 2: per-computer tags, stock T3 environment_id, admission ceilings, and read-only recommend.
//! - Phase 3: Dual-Lane leases (1 exclusive desktop + N load-gated headless compute slots),
//!   server-side tool fence, Take Control (desktop-only) vs Pause All (both lanes),
//!   isolated per-task job settlement, daemon restart settlement, and additive v7 schema migration.

use super::*;

async fn as_conn(c: &Controller, conn: &str, agent: &str, tool: &str, args: Value) -> Value {
    c.call("vesper", conn, agent, tool, args, Cancel::new()).await.envelope
}

#[test]
fn compute_lane_disabled_by_default_refuses_compute_begin() {
    run(async {
        let rig = rig(false);
        let c = &rig.controller;
        let reply = call(
            c,
            "computer_begin",
            json!({ "goal": "run build", "lane": "compute", "request_id": "comp-disabled-1" }),
        )
        .await;
        assert_eq!(code(&reply), "CAPABILITY_UNAVAILABLE", "disabled compute lane must refuse cleanly: {reply}");
        assert_eq!(reply["error"]["execution_not_started"], json!(true), "{reply}");
    });
}

#[test]
fn compute_lane_refuses_logins_and_desktop_or_browser_tools_server_side() {
    run(async {
        let rig = rig(false);
        rig.controller.set_fleet_config_for_test(crate::controller::FleetConfig {
            tags: vec!["code".into(), "gpu".into()],
            t3_environment_id: Some("env_quillan_1".into()),
            max_compute_jobs: 2,
            max_cpu_pct: 100,
            min_free_ram_gib: 0,
            max_watts: 0,
        });
        let c = &rig.controller;

        // Compute begin with logins must be refused before starting anything.
        let with_logins = call(
            c,
            "computer_begin",
            json!({ "goal": "bad login compute", "lane": "compute", "logins": ["github.com"], "request_id": "comp-login-1" }),
        )
        .await;
        assert_eq!(code(&with_logins), "INVALID_ARGUMENT", "{with_logins}");

        // Valid compute begin succeeds without touching the desktop.
        let began = call(
            c,
            "computer_begin",
            json!({ "goal": "headless compile", "lane": "compute", "request_id": "comp-1" }),
        )
        .await;
        assert_eq!(began["status"], "ok", "{began}");
        assert_eq!(began["result"]["lane"], "compute", "{began}");
        let task_ref = began["result"]["task_ref"].as_str().unwrap().to_string();

        // Calling computer_observe, computer_act, or browser_act on a compute task is refused server-side.
        for (tool, args) in [
            ("computer_observe", json!({ "task_ref": task_ref })),
            ("computer_act", json!({ "task_ref": task_ref, "request_id": "act-1", "steps": [{ "action": { "kind": "key", "keys": "Return" } }] })),
            ("browser_act", json!({ "task_ref": task_ref, "request_id": "br-1", "action": { "kind": "navigate", "url": "https://example.com" } })),
        ] {
            let refused = call(c, tool, args).await;
            assert_eq!(code(&refused), "CAPABILITY_UNAVAILABLE", "{tool} must be fenced on compute lane: {refused}");
            assert_eq!(refused["error"]["execution_not_started"], json!(true), "{tool}: {refused}");
        }
        assert!(rig.desktop.acts.borrow().is_empty(), "fenced compute tools must produce zero desktop effects");

        // Headless computer_exec works on the compute task.
        let exec = call(
            c,
            "computer_exec",
            json!({ "task_ref": task_ref, "request_id": "ex-1", "command": ["/bin/sh", "-c", "echo compute-ok"] }),
        )
        .await;
        assert_eq!(exec["status"], "ok", "{exec}");
        assert!(exec["result"]["job"]["stdout"].as_str().unwrap_or("").contains("compute-ok"), "{exec}");

        let fin = call(
            c,
            "computer_finish",
            json!({ "task_ref": task_ref, "request_id": "fin-1", "outcome": "complete", "summary": "done" }),
        )
        .await;
        assert_eq!(fin["status"], "ok", "{fin}");
    });
}

#[test]
fn two_concurrent_compute_tasks_and_one_desktop_task_run_isolated_and_enforce_slot_cap() {
    run(async {
        let rig = rig(false);
        rig.controller.set_fleet_config_for_test(crate::controller::FleetConfig {
            tags: vec!["code".into()],
            t3_environment_id: None,
            max_compute_jobs: 2,
            max_cpu_pct: 100,
            min_free_ram_gib: 0,
            max_watts: 0,
        });
        let c = &rig.controller;

        // 1. Acquire desktop lane.
        let desktop_task = begin(c).await;

        // 2. Acquire two concurrent compute tasks on distinct connections.
        let c1 = as_conn(c, "conn_c1", "codex", "computer_begin", json!({ "goal": "build A", "lane": "compute", "request_id": "c1" })).await;
        assert_eq!(c1["status"], "ok", "{c1}");
        let t1 = c1["result"]["task_ref"].as_str().unwrap().to_string();

        let c2 = as_conn(c, "conn_c2", "claude", "computer_begin", json!({ "goal": "build B", "lane": "compute", "request_id": "c2" })).await;
        assert_eq!(c2["status"], "ok", "{c2}");
        let t2 = c2["result"]["task_ref"].as_str().unwrap().to_string();

        // Workspaces must be distinct.
        assert_ne!(c1["result"]["workspace"], c2["result"]["workspace"]);

        // 3. A 3rd compute task exceeds max_compute_jobs=2 -> BUSY.
        let c3 = as_conn(c, "conn_c3", "codex", "computer_begin", json!({ "goal": "build C", "lane": "compute", "request_id": "c3" })).await;
        assert_eq!(code(&c3), "BUSY", "3rd compute slot must return BUSY: {c3}");

        // 4. Start background jobs in both compute tasks.
        let j1 = as_conn(c, "conn_c1", "codex", "computer_exec", json!({
            "task_ref": t1, "request_id": "j1", "background": true,
            "command": ["/bin/sh", "-c", "sleep 30"], "timeout_ms": 60000
        })).await;
        assert_eq!(j1["status"], "pending", "{j1}");
        let j2 = as_conn(c, "conn_c2", "claude", "computer_exec", json!({
            "task_ref": t2, "request_id": "j2", "background": true,
            "command": ["/bin/sh", "-c", "while [ ! -f done2 ]; do sleep 0.05; done; echo ok2"], "timeout_ms": 60000
        })).await;
        assert_eq!(j2["status"], "pending", "{j2}");

        // 5. Finishing compute task 1 cancels ONLY task 1 jobs; task 2 and desktop task remain alive!
        let fin1 = as_conn(c, "conn_c1", "codex", "computer_finish", json!({
            "task_ref": t1, "request_id": "fin1", "outcome": "cancelled", "summary": "stop build A"
        })).await;
        assert_eq!(fin1["status"], "ok", "{fin1}");
        assert!(!c.storage.has_active_jobs(Some(&t1)), "task 1 job should be settled");
        assert!(c.storage.has_active_jobs(Some(&t2)), "task 2 job must stay running");
        assert_eq!(c.journal.get_active_lease().unwrap().unwrap().task_ref, desktop_task, "desktop lease must stay intact");

        // 6. Complete task 2 and desktop cleanly.
        let ws2 = c.storage.workspace(&t2, false).unwrap();
        std::fs::write(ws2.join("done2"), b"go").unwrap();
        let w2 = as_conn(c, "conn_c2", "claude", "computer_wait", json!({
            "task_ref": t2, "for": { "op": j2["result"]["op_ref"] }, "deadline_ms": 5000
        })).await;
        assert_eq!(w2["status"], "ok", "{w2}");
        let fin2 = as_conn(c, "conn_c2", "claude", "computer_finish", json!({
            "task_ref": t2, "request_id": "fin2", "outcome": "complete", "summary": "done B"
        })).await;
        assert_eq!(fin2["status"], "ok", "{fin2}");
        let find = call(c, "computer_finish", json!({
            "task_ref": desktop_task, "request_id": "find", "outcome": "complete", "summary": "desktop done"
        })).await;
        assert_eq!(find["status"], "ok", "{find}");
        assert!(!c.storage.has_active_jobs(None));
    });
}

#[test]
fn take_control_pauses_only_desktop_while_pause_all_settles_both_lanes() {
    run(async {
        let rig = rig(true);
        rig.controller.set_fleet_config_for_test(crate::controller::FleetConfig {
            tags: vec!["code".into()],
            t3_environment_id: None,
            max_compute_jobs: 2,
            max_cpu_pct: 100,
            min_free_ram_gib: 0,
            max_watts: 0,
        });
        let c = &rig.controller;

        // Start 1 desktop task with an active job + 1 compute task with an active job.
        let dt = begin(c).await;
        let dj = call(c, "computer_exec", json!({
            "task_ref": dt, "request_id": "dj", "background": true,
            "command": ["/bin/sh", "-c", "sleep 30"], "timeout_ms": 60000
        })).await;
        assert_eq!(dj["status"], "pending", "{dj}");

        let ct_reply = as_conn(c, "conn_c1", "codex", "computer_begin", json!({ "goal": "compile", "lane": "compute", "request_id": "ct1" })).await;
        assert_eq!(ct_reply["status"], "ok", "{ct_reply}");
        let ct = ct_reply["result"]["task_ref"].as_str().unwrap().to_string();
        let cj = as_conn(c, "conn_c1", "codex", "computer_exec", json!({
            "task_ref": ct, "request_id": "cj", "background": true,
            "command": ["/bin/sh", "-c", "sleep 30"], "timeout_ms": 60000
        })).await;
        assert_eq!(cj["status"], "pending", "{cj}");

        // Person takes control of desktop.
        let st = c.operator_call("vesper", operator_action(c, "status")).await.unwrap();
        let mut take_act = operator_action(c, "take_control");
        take_act["expected_owner"] = st["owner"].clone();
        take_act["expected_ownership_revision"] = st["ownership_revision"].clone();
        let taken = c.operator_call("vesper", take_act).await.unwrap();
        assert_eq!(taken["owner"], "operator:vesper", "{taken}");

        // Desktop job is cancelled; compute job MUST STILL BE RUNNING!
        assert!(!c.storage.has_active_jobs(Some(&dt)), "Take Control must cancel desktop job");
        assert!(c.storage.has_active_jobs(Some(&ct)), "Take Control must NOT kill compute-lane job");
        let desktop_act = call(c, "computer_observe", json!({ "task_ref": dt })).await;
        assert_eq!(code(&desktop_act), "HUMAN_CONTROL", "desktop lane must be fenced during Take Control");

        // Explicit Pause All settles BOTH desktop and compute!
        let paused = c.operator_call("vesper", operator_action(c, "pause")).await.unwrap();
        assert_eq!(paused["paused"], json!(true), "{paused}");
        assert!(!c.storage.has_active_jobs(Some(&ct)), "Pause All must settle compute-lane job");
        let new_comp = as_conn(c, "conn_c2", "codex", "computer_begin", json!({ "goal": "after pause", "lane": "compute", "request_id": "ct2" })).await;
        assert_eq!(code(&new_comp), "HUMAN_CONTROL", "Pause All must refuse new compute tasks: {new_comp}");
    });
}

#[test]
fn recommend_returns_t3_environment_id_and_excludes_over_ceiling_or_missing_tag() {
    run(async {
        let rig = rig(false);
        rig.controller.set_fleet_config_for_test(crate::controller::FleetConfig {
            tags: vec!["code".into(), "gpu".into()],
            t3_environment_id: Some("env_tater_gpu".into()),
            max_compute_jobs: 4,
            max_cpu_pct: 85,
            min_free_ram_gib: 1,
            max_watts: 500,
        });
        let c = &rig.controller;
        c.set_telemetry_for_test(Some(crate::controller::telemetry::SystemTelemetry {
            cpu_pct: 20,
            cpu_cores: 16,
            load_1m: 2.0,
            ram_used_mib: 16384,
            ram_total_mib: 65536,
            ram_free_mib: 49152,
            disk_free_gib: 200,
            disk_used_pct: 40,
            gpu: Some(crate::controller::telemetry::GpuTelemetry {
                name: "RTX 4090".into(),
                util_pct: 15,
                vram_used_mib: 2048,
                vram_total_mib: 24576,
                watts: Some(180),
                temp_c: Some(54),
            }),
            watts: Some(180),
            temp_c: Some(54),
            headroom: 82,
            sampled_at_ms: 1_790_000_000_000,
        }));

        // Matching tag returns recommendation with t3_environment_id.
        let rec = call(c, "computer_status", json!({ "recommend": { "lane": "compute", "require": { "tags": ["gpu"] } } })).await;
        assert_eq!(rec["status"], "ok", "{rec}");
        let list = rec["result"]["recommended"].as_array().expect("recommended array");
        assert_eq!(list.len(), 1, "{rec}");
        assert_eq!(list[0]["t3_environment_id"], "env_tater_gpu");
        // Recommend must NOT acquire any lease.
        assert!(c.journal.get_active_lease().unwrap().is_none());

        // Missing tag excludes this computer with an honest reason.
        let miss = call(c, "computer_status", json!({ "recommend": { "lane": "compute", "require": { "tags": ["video"] } } })).await;
        assert_eq!(miss["status"], "ok", "{miss}");
        assert_eq!(miss["result"]["recommended"].as_array().unwrap().len(), 0, "{miss}");
        let excl = miss["result"]["excluded"].as_array().unwrap();
        assert_eq!(excl.len(), 1, "{miss}");
        assert!(excl[0]["reason"].as_str().unwrap_or("").contains("video"), "{miss}");

        // Over power cap excludes the computer with an honest watt reason.
        c.set_telemetry_for_test(Some(crate::controller::telemetry::SystemTelemetry {
            cpu_pct: 20,
            cpu_cores: 16,
            load_1m: 2.0,
            ram_used_mib: 16384,
            ram_total_mib: 65536,
            ram_free_mib: 49152,
            disk_free_gib: 200,
            disk_used_pct: 40,
            gpu: None,
            watts: Some(550),
            temp_c: Some(72),
            headroom: 75,
            sampled_at_ms: 1_790_000_000_000,
        }));
        let hot = call(c, "computer_status", json!({ "recommend": { "lane": "compute", "require": { "tags": ["gpu"] } } })).await;
        assert_eq!(hot["result"]["recommended"].as_array().unwrap().len(), 0, "{hot}");
        assert!(hot["result"]["excluded"][0]["reason"].as_str().unwrap_or("").contains("550W > 500W"), "{hot}");
    });
}


#[test]
fn restart_revokes_compute_leases_and_operator_cancel_compute_task_is_isolated() {
    run(async {
        let dir = PathBuf::from(format!("/tmp/ibara-dual-restart-{}", id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(AtomicI64::new(1_790_000_000_000));
        let desktop = Rc::new(FakeDesktop::default());
        desktop.session.set(true);
        let c = open(&dir, &clock, &desktop, false);
        c.set_fleet_config_for_test(crate::controller::FleetConfig {
            tags: vec!["code".into()],
            t3_environment_id: None,
            max_compute_jobs: 3,
            max_cpu_pct: 100,
            min_free_ram_gib: 0,
            max_watts: 0,
        });

        let c1 = as_conn(&c, "conn_1", "codex", "computer_begin", json!({ "goal": "job 1", "lane": "compute", "request_id": "r1" })).await;
        let t1 = c1["result"]["task_ref"].as_str().unwrap().to_string();
        let c2 = as_conn(&c, "conn_2", "claude", "computer_begin", json!({ "goal": "job 2", "lane": "compute", "request_id": "r2" })).await;
        let t2 = c2["result"]["task_ref"].as_str().unwrap().to_string();

        // Operator cancels ONLY t1; t2 stays active!
        let mut cancel_act = operator_action(&c, "cancel_compute_task");
        cancel_act["task_ref"] = json!(t1);
        let cancelled = c.operator_call("vesper", cancel_act).await.unwrap();
        assert_eq!(cancelled["ok"], json!(true));
        assert_eq!(cancelled["lanes"]["compute"]["active"], json!(1));
        assert!(c.journal.get_active_compute_lease_for_task(&t1).unwrap().is_none());
        assert!(c.journal.get_active_compute_lease_for_task(&t2).unwrap().is_some());

        // Simulate daemon restart: reopen Controller on same state dir.
        drop(c);
        let c_after = open(&dir, &clock, &desktop, false);
        assert!(c_after.journal.list_active_compute_leases().unwrap().is_empty(), "restart must revoke active compute leases");
        assert_eq!(c_after.journal.get_task(&t2).unwrap().unwrap().state, "interrupted");
        let after_call = as_conn(&c_after, "conn_2", "claude", "computer_exec", json!({
            "task_ref": t2, "request_id": "after-restart", "command": ["/bin/sh", "-c", "echo nope"]
        })).await;
        assert_eq!(code(&after_call), "LEASE_EXPIRED", "stale compute lease must fail after restart: {after_call}");
        let _ = std::fs::remove_dir_all(&dir);
    });
}
