//! Failure cases for narrow/clipped tiled browser windows (issue #23;
//! docs/narrow-tiled-browser-failure-cases.md). Written before the code.
use super::*;

fn tiled_browser_rig(rect: Rect, locate: Value) -> Rig {
    let rig = rig(false);
    let chromium = Win { rect, tiled: true, ..win("0x9", 300, "chromium", "Practice - Chromium", true, false) };
    rig.desktop.windows.replace(vec![chromium]);
    let nodes = json!([
        { "role": "button", "name": "Settings", "actions": ["click"], "states": [], "token": "t1" },
        { "role": "listbox", "name": "Options", "actions": ["scroll"], "states": [], "token": "t2" },
    ]);
    let mut extension = rig.desktop.extension.borrow_mut();
    extension.insert(
        "observe".into(),
        json!({ "capture": "c1", "documentId": "d1", "url": "https://ibara.app/practice", "title": "Practice", "count": 2, "nodes": nodes }),
    );
    extension.insert("locate".into(), locate.clone());
    extension.insert("reveal".into(), locate);
    extension.insert("verify".into(), json!({ "observed": true, "hit": true }));
    drop(extension);
    rig
}

fn click_b1_browser(task: &str, request_id: &str) -> Value {
    json!({ "task_ref": task, "request_id": request_id, "action": { "kind": "click", "target": "b1" } })
}

fn click_b1_computer(task: &str, request_id: &str) -> Value {
    json!({ "task_ref": task, "request_id": request_id, "steps": [{ "action": { "kind": "click", "target": "b1" } }] })
}

#[test]
fn narrow_tiled_browser_window_clicks_visible_element_via_both_tools() {
    // Failure case 1: Hyprland tile 466x249 at (1442, 819), Chromium min width 520x249, inner 520x162.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 1442, y: 819, width: 466, height: 249 },
            json!({ "x": 170, "y": 18, "outer": [520, 249], "inner": [520, 162], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env1 = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(env1["result"]["steps"][0]["outcome"], "done", "{env1}");
        let env2 = call(&rig.controller, "computer_act", click_b1_computer(&task, "act-2")).await;
        assert_eq!(env2["result"]["steps"][0]["outcome"], "done", "{env2}");
        let acts = rig.desktop.acts.borrow().clone();
        assert_eq!(acts.len(), 2, "{acts:?}");
        // Desktop coords: x = 1442 + 170 = 1612.0, y = 819 + (249 - 162) + 18 = 924.0
        for act in &acts {
            assert!(act.contains("x: 1612.0, y: 924.0"), "expected exact flush-top-left mapping: {act}");
        }
    });
}

#[test]
fn short_tiled_browser_window_clicks_visible_element() {
    // Failure case 2: width agrees (941 == 941), height clipped (200 < 260), top = 87, y = 50 -> local_y = 137 < 200.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 12, y: 38, width: 941, height: 200 },
            json!({ "x": 100, "y": 50, "outer": [941, 260], "inner": [941, 173], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(env["result"]["steps"][0]["outcome"], "done", "{env}");
        let acts = rig.desktop.acts.borrow().clone();
        assert!(acts[0].contains("x: 112.0, y: 175.0"), "{acts:?}");
    });
}

#[test]
fn narrow_tiled_browser_refuses_element_in_clipped_right_strip() {
    // Failure case 3 & 9: x = 490 is inside Chromium's 520px viewport but past Hyprland's 466px tile edge.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 1442, y: 819, width: 466, height: 249 },
            json!({ "x": 490, "y": 18, "outer": [520, 249], "inner": [520, 162], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env = call(&rig.controller, "computer_act", click_b1_computer(&task, "act-1")).await;
        assert_eq!(code(&env), "CAPABILITY_UNAVAILABLE", "{env}");
        assert_eq!(env["error"]["execution_not_started"], true, "{env}");
        assert_eq!(rig.desktop.acts(), 0, "must never click outside the visible tile");
        let msg = env["error"]["message"].as_str().unwrap_or("");
        let next = env["error"]["next"].as_str().unwrap_or("");
        assert!(!msg.contains("use computer_act on the browser window"), "circular advice: {msg}");
        assert!(msg.contains("466") && msg.contains("520"), "names window and page sizes: {msg}");
        assert!(next.to_lowercase().contains("maximize") || next.to_lowercase().contains("widen"), "actionable next: {next}");
    });
}

#[test]
fn short_tiled_browser_refuses_element_in_clipped_bottom_strip() {
    // Failure case 4: rect height 200, outer height 260, top = 87, y = 130 -> local_y = 217 >= 200.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 12, y: 38, width: 941, height: 200 },
            json!({ "x": 100, "y": 130, "outer": [941, 260], "inner": [941, 173], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(code(&env), "CAPABILITY_UNAVAILABLE", "{env}");
        assert_eq!(env["error"]["execution_not_started"], true, "{env}");
        assert_eq!(rig.desktop.acts(), 0, "must never click below the visible tile");
    });
}

#[test]
fn zoomed_narrow_tiled_window_checks_scaled_clip_boundary() {
    // Failure case 5: zoom = 1.25, rect = 466x508, outer = 520x508, inner = 416x336.8 (top = 87).
    // x = 200 -> local_x = 250 (< 466) succeeds; x = 390 -> local_x = 487.5 (>= 466) refuses.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 100, y: 40, width: 466, height: 508 },
            json!({ "x": 200, "y": 40, "outer": [520, 508], "inner": [416, 336.8], "zoom": 1.25 }),
        );
        let task = observe_page(&rig.controller).await;
        let ok = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(ok["result"]["steps"][0]["outcome"], "done", "{ok}");
        let acts = rig.desktop.acts.borrow().clone();
        // x = 100 + 200*1.25 = 350.0, y = 40 + (508 - 336.8*1.25) + 40*1.25 = 40 + 87 + 50 = 177.0
        assert!(acts[0].contains("x: 350.0, y: 177.0"), "{acts:?}");

        // Now move target to CSS x = 390 (< 466 unscaled, but 487.5 >= 466 scaled).
        rig.desktop.extension.borrow_mut().insert(
            "locate".into(),
            json!({ "x": 390, "y": 40, "outer": [520, 508], "inner": [416, 336.8], "zoom": 1.25 }),
        );
        let refused = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-2")).await;
        assert_eq!(code(&refused), "CAPABILITY_UNAVAILABLE", "{refused}");
        assert_eq!(rig.desktop.acts(), 1, "scaled point past 466px tile edge must be refused");
    });
}

#[test]
fn scaling_mismatch_on_both_axes_still_refuses_with_non_circular_guidance() {
    // Failure case 6 & 9: 2x DPI mismatch (466x249 vs 932x498) disagrees on BOTH axes.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 100, y: 40, width: 466, height: 249 },
            json!({ "x": 100, "y": 40, "outer": [932, 498], "inner": [932, 324], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env = call(&rig.controller, "computer_act", click_b1_computer(&task, "act-1")).await;
        assert_eq!(code(&env), "CAPABILITY_UNAVAILABLE", "{env}");
        assert_eq!(env["error"]["execution_not_started"], true, "{env}");
        assert_eq!(rig.desktop.acts(), 0, "true scaling mismatch must never click");
        let msg = env["error"]["message"].as_str().unwrap_or("");
        let next = env["error"]["next"].as_str().unwrap_or("");
        assert!(!msg.contains("use computer_act on the browser window"), "circular advice: {msg}");
        assert!(msg.contains("466x249") && msg.contains("932x498"), "reports mismatched sizes: {msg}");
        assert!(next.contains("image") && (next.contains("pixel") || next.contains("coordinates")), "names pixel-coordinate fallback: {next}");
    });
}

#[test]
fn window_larger_than_page_still_refuses() {
    // Failure case 7: rect.width (600) > outerWidth (520) is never compositor clipping.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 0, y: 0, width: 600, height: 508 },
            json!({ "x": 100, "y": 40, "outer": [520, 508], "inner": [520, 421], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let env = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(code(&env), "CAPABILITY_UNAVAILABLE", "{env}");
        assert_eq!(rig.desktop.acts(), 0);
    });
}

#[test]
fn side_panel_and_bottom_devtools_still_refuse_in_narrow_tiled_window() {
    // Failure case 8 & 9: side panel and bottom DevTools are still caught in a narrow tile, with non-circular guidance.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 0, y: 0, width: 466, height: 508 },
            json!({ "x": 100, "y": 40, "outer": [520, 508], "inner": [320, 421], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let side = call(&rig.controller, "computer_act", click_b1_computer(&task, "act-1")).await;
        assert_eq!(code(&side), "CAPABILITY_UNAVAILABLE", "{side}");
        assert!(!side["error"]["message"].as_str().unwrap_or("").contains("use computer_act on the browser window"), "{side}");
        assert!(side["error"]["next"].as_str().unwrap_or("").contains("image"), "{side}");

        rig.desktop.extension.borrow_mut().insert(
            "locate".into(),
            json!({ "x": 100, "y": 40, "outer": [520, 508], "inner": [520, 200], "zoom": 1 }),
        );
        let bottom = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-2")).await;
        assert_eq!(code(&bottom), "CAPABILITY_UNAVAILABLE", "{bottom}");
        assert!(!bottom["error"]["message"].as_str().unwrap_or("").contains("use computer_act on the browser window"), "{bottom}");
        assert_eq!(rig.desktop.acts(), 0);
    });
}

#[test]
fn narrow_tiled_browser_scroll_targets_visible_element_and_falls_back_when_clipped() {
    // Failure case 10: scroll targets the visible point in a narrow tile, and falls back to at: None when clipped.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 1442, y: 819, width: 466, height: 249 },
            json!({ "x": 170, "y": 50, "outer": [520, 249], "inner": [520, 162], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let scroll_visible = json!({ "task_ref": task, "request_id": "scr-1", "action": { "kind": "scroll", "target": "b2", "dy": 3 } });
        let env1 = call(&rig.controller, "browser_act", scroll_visible).await;
        assert_eq!(env1["result"]["steps"][0]["outcome"], "done", "{env1}");
        let acts1 = rig.desktop.acts.borrow().clone();
        assert!(acts1[0].contains("Scroll") && acts1[0].contains("1612.0") && acts1[0].contains("956.0"), "scroll should target element point: {acts1:?}");

        // Move target into the clipped right strip (x = 490 >= 466): scroll falls back safely to window (at: None).
        rig.desktop.extension.borrow_mut().insert(
            "reveal".into(),
            json!({ "x": 490, "y": 50, "outer": [520, 249], "inner": [520, 162], "zoom": 1 }),
        );
        let scroll_clipped = json!({ "task_ref": task, "request_id": "scr-2", "action": { "kind": "scroll", "target": "b2", "dy": 3 } });
        let env2 = call(&rig.controller, "browser_act", scroll_clipped).await;
        assert_eq!(env2["result"]["steps"][0]["outcome"], "done", "{env2}");
        let acts2 = rig.desktop.acts.borrow().clone();
        assert!(acts2[1].contains("at: None"), "clipped scroll target must not send wheel outside tile: {acts2:?}");
    });
}

#[test]
fn negative_or_zero_geometry_refuses_before_input() {
    // Failure case 11: negative page coordinate or non-positive zoom is refused cleanly.
    run(async {
        let rig = tiled_browser_rig(
            Rect { x: 100, y: 40, width: 466, height: 249 },
            json!({ "x": -10, "y": 18, "outer": [520, 249], "inner": [520, 162], "zoom": 1 }),
        );
        let task = observe_page(&rig.controller).await;
        let neg = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-1")).await;
        assert_eq!(code(&neg), "CAPABILITY_UNAVAILABLE", "{neg}");
        assert_eq!(rig.desktop.acts(), 0);

        rig.desktop.extension.borrow_mut().insert(
            "locate".into(),
            json!({ "x": 50, "y": 18, "outer": [520, 249], "inner": [520, 162], "zoom": 0 }),
        );
        let zero_zoom = call(&rig.controller, "browser_act", click_b1_browser(&task, "act-2")).await;
        assert_eq!(code(&zero_zoom), "CAPABILITY_UNAVAILABLE", "{zero_zoom}");
        assert_eq!(rig.desktop.acts(), 0);
    });
}

