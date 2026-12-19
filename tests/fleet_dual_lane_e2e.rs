//! Multi-process end-to-end proof for Phases 1–3:
//! - Two real `ibarad` daemons (`tulip1` workstation with tags `gpu,video,code`,
//!   `t3_environment_id = "env_tulip1_gpu"`, `max_compute_jobs = 2`; `hazel`
//!   browser box with tags `browser,qa`, `t3_environment_id = "env_hazel_browser"`,
//!   `max_compute_jobs = 0`).
//! - Real `ibara operator` pairing & `operator-status` telemetry checks.
//! - Real `ibara mcp` fleet router (`computer_status()`, `computer_status({recommend})`,
//!   tag/lane/headroom routing, `request_id` replay pinning, server-side desktop fence).
//! - Real `ibara work --lane compute --tag code` running concurrently alongside a
//!   second compute task, slot cap enforcement (`BUSY`), isolated per-task finish,
//!   and explicit Pause All settling remaining compute work cleanly.
//!
//! Set `IBARA_E2E_ARTIFACT=/path/to/receipt.json` to write a verifiable JSON receipt.

mod support;

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use support::*;


/// Extends `support::FAKE_SSH` so `ibara mcp` / `ibara work` (`-l ibara-agent HOST mcp`)
/// resolves its enrolled key against the target's `authorized/ibara-op-*` just like real sshd.
const VESPER_SSH: &str = r#"#!/bin/sh
login= key= known= alias=
orig="$*"
while [ $# -gt 2 ]; do
  case "$1" in
    -l) login=$2; shift 2 ;;
    -i) key=$2; shift 2 ;;
    -p) shift 2 ;;
    -o) case "$2" in
          UserKnownHostsFile=*) known=${2#UserKnownHostsFile=} ;;
          HostKeyAlias=*) alias=${2#HostKeyAlias=} ;;
        esac
        shift 2 ;;
    *) shift ;;
  esac
done
if [ "$login" != "ibara-agent" ]; then
  exec "$FALLBACK_SSH" $orig
fi
host=$1 command=$2
root=$(sed -n "s/^$host //p" "$FAKE_SSH_ROUTES" | head -n 1)
[ -n "$root" ] || { echo "ssh: connect to host $host port 2222: Connection refused" >&2; exit 255; }
grep -qxF "$alias $(cut -d' ' -f1,2 "$root/host_ed25519.pub")" "$known" || { echo "Host key verification failed." >&2; exit 255; }
offered=$(ssh-keygen -y -f "$key" | cut -d' ' -f2)
principal=
for f in "$root"/authorized/ibara-op-*; do
  [ -f "$f" ] || continue
  enrolled=$(cut -d' ' -f2 "$f" 2>/dev/null)
  if [ -n "$offered" ] && [ "$offered" = "$enrolled" ]; then
    principal=$(basename "$f")
    principal=${principal#ibara-op-}
    break
  fi
done
[ -n "$principal" ] || { echo "ibara-agent@$host: Permission denied (publickey)." >&2; exit 255; }
export SSH_ORIGINAL_COMMAND="$command"
exec "$FAKE_IBARA" agent-entry "$principal" "$root/run/controller.sock" "$root/gateway.key" "$root/state/operator-keys/$principal.key"
"#;

fn write_settings(target: &Target, toml: &str) {
    let dir = target.home().join(".config/ibara");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.toml"), toml).unwrap();
}

fn add_own(console: &mut Console, node_name: &str) -> String {
    let started = console.ok("pair-start", &[node_name]);
    let paired = console.settled(started["request_id"].as_str().unwrap());
    assert_eq!(paired["state"], "paired", "{paired}");
    paired["computer_id"].as_str().unwrap().to_string()
}

fn on(console: &mut Console, computer: &str, epoch: &str, command: &str, extra: &[&str]) -> Value {
    let mut args = vec!["--computer", computer, "--epoch", epoch];
    args.extend_from_slice(extra);
    console.ask(command, &args)
}

/// Real `ibara mcp` fleet router client speaking MCP JSON-RPC over stdio.
struct FleetMcp {
    child: Child,
    input: ChildStdin,
    replies: mpsc::Receiver<Value>,
    next_id: u64,
}

impl FleetMcp {
    fn start(world: &World, console: &Console, agent_name: &str) -> Self {
        let mut cmd = Command::new(IBARA);
        cmd.args(["mcp", "--directory-db"])
            .arg(console.home.join(".local/state/ibara/operator.sqlite"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        world.machine_env(&mut cmd, node("vesper"));
        cmd.env("HOME", &console.home).env("FALLBACK_SSH", world.root.join("bin/ssh"));
        let mut child = cmd.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if let Ok(msg) = serde_json::from_str::<Value>(&line) {
                    if msg.get("id").is_some() && tx.send(msg).is_err() {
                        break;
                    }
                }
            }
        });
        let mut client = Self { child, input, replies, next_id: 1 };
        writeln!(
            client.input,
            "{}",
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": agent_name, "version": "1" }
                }
            })
        )
        .unwrap();
        client.input.flush().unwrap();
        client.replies.recv_timeout(Duration::from_secs(20)).expect("mcp initialize");
        writeln!(client.input, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
        client.input.flush().unwrap();
        client
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        writeln!(
            self.input,
            "{}",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": tool, "arguments": args }
            })
        )
        .unwrap();
        self.input.flush().unwrap();
        let reply = self.replies.recv_timeout(Duration::from_secs(30)).expect("mcp tools/call reply");
        assert_eq!(reply["id"], id, "{reply}");
        reply["result"]["structuredContent"].clone()
    }
}

impl Drop for FleetMcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_work_cli(world: &World, console: &Console, extra: &[&str]) -> (i32, Value, String) {
    let mut cmd = Command::new(IBARA);
    cmd.arg("work")
        .arg("--directory-db")
        .arg(console.home.join(".local/state/ibara/operator.sqlite"))
        .args(extra);
    world.machine_env(&mut cmd, node("vesper"));
    cmd.env("HOME", &console.home);
    let out = cmd.output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let parsed = serde_json::from_str(&stdout).unwrap_or_else(|_| json!({ "raw": stdout }));
    (code, parsed, stderr)
}

#[test]
fn fleet_telemetry_capability_routing_and_dual_lane_compute_end_to_end() {
    let started_at = Instant::now();
    let world = World::new("fleet-dual-lane");
    write_executable(&world.machine_bin("vesper").join("ssh"), VESPER_SSH);

    // 1. Start two real `ibarad` targets + console on `vesper`.
    let tulip1 = Target::start(&world, node("tulip1"), Some("Tulip1"), 300_000);
    let hazel = Target::start(&world, node("hazel"), Some("Hazel"), 300_000);
    let vesper_target = Target::start(&world, node("vesper"), None, 300_000);

    // Configure role tags, stock T3 environment IDs, and dual-lane compute slots via real settings.toml.
    write_settings(
        &tulip1,
        r#"[general]
tags = "gpu,video,code"
t3_environment_id = "env_tulip1_gpu"

[agents]
max_compute_jobs = 2
max_cpu_pct = 100
min_free_ram_gib = 0
max_watts = 0
"#,
    );
    write_settings(
        &hazel,
        r#"[general]
tags = "browser,qa"
t3_environment_id = "env_hazel_browser"

[agents]
max_compute_jobs = 0
max_cpu_pct = 100
min_free_ram_gib = 0
max_watts = 0
"#,
    );

    let fallback_ssh = world.root.join("bin/ssh");
    let mut vesper = Console::start_with(&world, "vesper", node("vesper"), Some(&vesper_target), &[("FALLBACK_SSH", fallback_ssh.as_os_str())]);
    let tulip1_id = add_own(&mut vesper, "tulip1");
    let hazel_id = add_own(&mut vesper, "hazel");

    let tulip1_epoch = vesper.ok("operator-session", &["--computer", &tulip1_id])["controller_epoch"]
        .as_str()
        .unwrap()
        .to_string();
    let hazel_epoch = vesper.ok("operator-session", &["--computer", &hazel_id])["controller_epoch"]
        .as_str()
        .unwrap()
        .to_string();

    // Resume both targets (daemons start paused by system).
    assert_eq!(tulip1.admin(&["resume"]).0, Some(0));
    assert_eq!(hazel.admin(&["resume"]).0, Some(0));

    // ---- Phase 1: Verify real operator-status telemetry & hardware on both daemons ----
    let op_t1 = on(&mut vesper, &tulip1_id, &tulip1_epoch, "operator-status", &[]);
    let t1_res = &op_t1["data"]["result"];
    assert!(t1_res["system"]["cpu_cores"].as_u64().unwrap_or(0) >= 1, "{op_t1}");
    assert!(t1_res["system"]["ram_total_mib"].as_u64().unwrap_or(0) > 0, "{op_t1}");
    assert!(t1_res["hardware"]["cpu_cores"].as_u64().unwrap_or(0) >= 1, "{op_t1}");
    assert_eq!(t1_res["tags"], json!(["gpu", "video", "code"]), "{op_t1}");
    assert_eq!(t1_res["t3_environment_id"], json!("env_tulip1_gpu"), "{op_t1}");
    assert_eq!(t1_res["lanes"]["compute"]["enabled"], json!(true), "{op_t1}");
    assert_eq!(t1_res["lanes"]["compute"]["max"], json!(2), "{op_t1}");

    let op_h = on(&mut vesper, &hazel_id, &hazel_epoch, "operator-status", &[]);
    let h_res = &op_h["data"]["result"];
    assert_eq!(h_res["tags"], json!(["browser", "qa"]), "{op_h}");
    assert_eq!(h_res["t3_environment_id"], json!("env_hazel_browser"), "{op_h}");
    assert_eq!(h_res["lanes"]["compute"]["enabled"], json!(false), "{op_h}");

    // ---- Phase 2: Real `ibara mcp` fleet status, placement recommendation, & capability routing ----
    let mut mcp1 = FleetMcp::start(&world, &vesper, "codex-a");
    let fleet_status = mcp1.call("computer_status", json!({}));
    assert_eq!(fleet_status["status"], "ok", "{fleet_status}");
    assert_eq!(fleet_status["result"]["computers"].as_array().unwrap().len(), 2, "{fleet_status}");

    // Placement recommendation for compute + tag "code": ONLY tulip1 with its stock T3 environment ID!
    let rec = mcp1.call(
        "computer_status",
        json!({ "recommend": { "lane": "compute", "require": { "tags": ["code"] }, "workload": "rust-build" } }),
    );
    assert_eq!(rec["status"], "ok", "{rec}");
    let recommended = rec["result"]["recommended"].as_array().unwrap();
    let excluded = rec["result"]["excluded"].as_array().unwrap();
    assert_eq!(recommended.len(), 1, "{rec}");
    assert_eq!(recommended[0]["t3_environment_id"], "env_tulip1_gpu", "{rec}");
    assert_eq!(excluded.len(), 1, "{rec}");
    assert!(excluded[0]["reason"].as_str().unwrap_or("").contains("code"), "{rec}");

    // Missing required tag refuses with CAPABILITY_UNAVAILABLE (never silently falls back).
    let miss = mcp1.call(
        "computer_begin",
        json!({ "goal": "needs tpu", "require": { "tags": ["tpu"] }, "request_id": "e2e-miss-1" }),
    );
    assert_eq!(miss["status"], "error", "{miss}");
    assert_eq!(miss["error"]["code"], "CAPABILITY_UNAVAILABLE", "{miss}");
    assert_eq!(miss["error"]["execution_not_started"], json!(true), "{miss}");

    // Auto-routed compute begin (no `computer` specified): routes to tulip1 and pins request_id!
    let b1 = mcp1.call(
        "computer_begin",
        json!({ "goal": "compute task 1", "lane": "compute", "require": { "tags": ["code"] }, "request_id": "e2e-comp-1" }),
    );
    assert_eq!(b1["status"], "ok", "{b1}");
    assert_eq!(b1["result"]["lane"], "compute", "{b1}");
    assert_eq!(b1["result"]["computer"]["name"], "Tulip1", "{b1}");
    let t1_task = b1["result"]["task_ref"].as_str().unwrap().to_string();

    // Replay same request_id returns exact same pinned task_ref on tulip1.
    let b1_replay = mcp1.call(
        "computer_begin",
        json!({ "goal": "compute task 1", "lane": "compute", "require": { "tags": ["code"] }, "request_id": "e2e-comp-1" }),
    );
    assert_eq!(b1_replay["status"], "ok", "{b1_replay}");
    assert_eq!(b1_replay["result"]["task_ref"], t1_task, "{b1_replay}");

    // ---- Phase 3: Server-side tool fence + concurrent `ibara work --lane compute` + slot cap + Pause All ----
    let fenced_act = mcp1.call(
        "computer_act",
        json!({ "task_ref": t1_task, "request_id": "e2e-act-1", "steps": [{ "action": { "kind": "key", "keys": "Return" } }] }),
    );
    assert_eq!(fenced_act["status"], "error", "{fenced_act}");
    assert_eq!(fenced_act["error"]["code"], "CAPABILITY_UNAVAILABLE", "{fenced_act}");
    assert_eq!(fenced_act["error"]["execution_not_started"], json!(true), "{fenced_act}");

    // Run real command inside compute task #1.
    let ex1 = mcp1.call(
        "computer_exec",
        json!({ "task_ref": t1_task, "request_id": "e2e-ex-1", "command": ["/bin/sh", "-c", "echo e2e-compute-1"] }),
    );
    assert_eq!(ex1["status"], "ok", "{ex1}");
    assert!(ex1["result"]["job"]["stdout"].as_str().unwrap_or("").contains("e2e-compute-1"), "{ex1}");

    // Launch a 2nd concurrent compute job via real `ibara work --lane compute --tag code`!
    let (w_code, w_out, w_err) = run_work_cli(
        &world,
        &vesper,
        &[
            "run",
            "--goal",
            "parallel work cli build",
            "--lane",
            "compute",
            "--tag",
            "code",
            "--request-id",
            "e2e-work-2",
            "--",
            "/bin/sh",
            "-c",
            "sleep 30",
        ],
    );
    assert_eq!(w_code, 0, "ibara work --lane compute failed: {w_out} {w_err}");
    let t2_task = w_out["work"]["task_ref"].as_str().unwrap().to_string();
    assert_ne!(t1_task, t2_task);

    // Operator status now sees 2/2 active compute slots on tulip1!
    let op_busy = on(&mut vesper, &tulip1_id, &tulip1_epoch, "operator-status", &[]);
    assert_eq!(op_busy["data"]["result"]["lanes"]["compute"]["active"], json!(2), "{op_busy}");
    assert_eq!(op_busy["data"]["result"]["lanes"]["compute"]["available"], json!(0), "{op_busy}");

    // A 3rd concurrent compute begin fails cleanly with BUSY (tulip1 2/2 full, hazel disabled).
    let mut mcp2 = FleetMcp::start(&world, &vesper, "codex-b");
    let b3 = mcp2.call(
        "computer_begin",
        json!({ "goal": "overflow compute", "lane": "compute", "require": { "tags": ["code"] }, "request_id": "e2e-comp-3" }),
    );
    assert_eq!(b3["status"], "error", "{b3}");
    assert_eq!(b3["error"]["code"], "BUSY", "{b3}");

    // Finish compute task #1: tulip1 drops to 1/2 active; work CLI task #2 stays alive!
    let fin1 = mcp1.call(
        "computer_finish",
        json!({ "task_ref": t1_task, "request_id": "e2e-fin-1", "outcome": "complete", "summary": "done 1" }),
    );
    assert_eq!(fin1["status"], "ok", "{fin1}");
    let op_one = on(&mut vesper, &tulip1_id, &tulip1_epoch, "operator-status", &[]);
    assert_eq!(op_one["data"]["result"]["lanes"]["compute"]["active"], json!(1), "{op_one}");

    // Explicit Pause All on tulip1 settles task #2 cleanly (0/2 active, 0 orphan jobs).
    let paused = on(&mut vesper, &tulip1_id, &tulip1_epoch, "operator-control", &["--op", "pause"]);
    assert!(paused["error"].is_null(), "{paused}");
    let op_after_pause = on(&mut vesper, &tulip1_id, &tulip1_epoch, "operator-status", &[]);
    assert_eq!(op_after_pause["data"]["result"]["lanes"]["compute"]["active"], json!(0), "{op_after_pause}");
    assert_eq!(op_after_pause["data"]["result"]["lanes"]["compute"]["paused"], json!(true), "{op_after_pause}");

    // Write verifiable E2E proof artifact when requested.
    if let Ok(path) = std::env::var("IBARA_E2E_ARTIFACT") {
        let receipt = json!({
            "suite": "fleet_dual_lane_e2e",
            "passed": true,
            "duration_ms": started_at.elapsed().as_millis() as u64,
            "phases": {
                "phase1_telemetry": {
                    "tulip1_system": t1_res["system"],
                    "tulip1_hardware": t1_res["hardware"],
                    "hazel_tags": h_res["tags"],
                },
                "phase2_routing": {
                    "recommend": rec["result"],
                    "missing_tag_refusal_code": miss["error"]["code"],
                    "replay_pinned_task_ref": t1_task,
                },
                "phase3_dual_lane": {
                    "fenced_desktop_tool_code": fenced_act["error"]["code"],
                    "work_cli_compute_task_ref": t2_task,
                    "peak_active_compute_slots": op_busy["data"]["result"]["lanes"]["compute"]["active"],
                    "slot_cap_refusal_code": b3["error"]["code"],
                    "after_task1_finish_active": op_one["data"]["result"]["lanes"]["compute"]["active"],
                    "after_pause_all_active": op_after_pause["data"]["result"]["lanes"]["compute"]["active"],
                }
            }
        });
        if let Some(parent) = Path::new(&path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
    }
}
