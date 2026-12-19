# 0.3.16

- Live hardware and load telemetry across the fleet: each computer now reports live CPU, RAM, root disk, GPU utilization and VRAM, power draw, thermal load, and a composite headroom score in `computer_status`, `operator_status`, and the Omarchy console.
- Role tags, capability and load-aware routing, and placement advisor: configure per-machine role tags (`general.tags`), external environment metadata (`general.t3_environment_id`), and headroom ceilings (`agents.max_compute_jobs`, `agents.max_cpu_pct`, `agents.min_free_ram_gib`, `agents.max_watts`); `computer_begin` routes automatically to the highest-headroom eligible computer with explicit `CAPABILITY_UNAVAILABLE` vs `BUSY` reasons, and `computer_status({ recommend })` ranks ready machines without acquiring a lease.
- Dual-lane compute leases: run concurrent headless background jobs (`lane: "compute"`) alongside an interactive `desktop` task without interrupting desktop work or Take Control; compute tasks enforce server-side headless fencing, isolated per-task workspaces, independent job cancellation, and `ibara work run --lane compute --tag ...` support.
- Added the `ibara settings` CLI (`ibara settings [--console] get|set|reset`) for inspecting and updating settings without editing TOML by hand.
- Improved unfocused and closed `browser_act` recovery hints: refusals now check live windows and name the exact browser surface ID to focus, or suggest launching Chromium when no browser window is open.
- Updated the bundled Omarchy console plugin (`io.zet.ibara`) to show live hardware telemetry, disk warnings, role tags, environment metadata, and Desktop/Compute lane occupancy.

# 0.3.15

- Fixed a duplicate `onLoginsChanged` signal handler in the bundled Omarchy console plugin (`Service.qml`) introduced in 0.3.14 that prevented the plugin service from loading and left the console unable to list computers.

# 0.3.14

- Hyprland 0.57+ and Omarchy 4.6 compatibility for the vendored Cua Hyprland plugin: replaced the hardcoded Hyprland 0.56.2 version pin with CMake header detection (`cua_detect_hyprland_window_api`) supporting both Hyprland 0.57+ (`mapped()`, `backend().isX11()`, `backend().pid()`, `m_exclusiveKeyboardLSes`, `popupHead()`, `IPointer::isVirtual() const`) and 0.56.2.
- Guarded `plugin.cua.enabled` in `/opt/agent-computer/cua/hyprland.lua` with `hl.get_config("plugin.cua.enabled") ~= nil` so Hyprland never displays a persistent `unknown config key 'plugin.cua.enabled'` error banner when the plugin has not loaded yet or fails a rebuild.
- Updated the bundled `cua-driver` from 0.34.1 to 0.47.5 so Hyprland 0.57+ IPC monitor replies (which omit `id` on an unused `specialWorkspace`) enumerate windows and capture screenshots cleanly.
- Updated the bundled Omarchy console plugin so timed-out sign-in requests remain visible in the console.

# 0.3.13

- Native AMD VA-API hardware streaming in `ibara-screen`: added VA-API packed H.264 slice header emission so AMD Radeon GPUs stream directly with `h264_vaapi` instead of falling back to Sunshine.
- Hardened `ibara-view` and viewer diagnostics: fixed OpenSSL 4 builds, removed the fragile `libplacebo` dependency from `ibara-view`, and surfaced immediate viewer launch errors in the console instead of silently revoking the stream.
- Fixed Hand Back pill and `ActionButton` tooltips in the Omarchy plugin so tooltips obey the hover delay and never block clicks.
- Improved agent typing and browser targeting: `browser_act type` recovers transparently from mid-string `KEY_IN_FLIGHT` interruptions via page readback, auto-reconciles superseded partial-typing unknowns on verified field replacement, names icon-only buttons from descendant labels, identifies covering overlays in `BLOCKED_BY_DIALOG`, and unclips nested scroll containers after scrolling into view.
- Extended post-`SIGKILL` job cleanup polling to 2 seconds so slow-exiting child processes do not prematurely leave a computer in `control_unsettled`.

# 0.3.12

- Click and scroll page elements in a narrow or short tiled browser window (#23). When Hyprland tiles Chromium narrower than its ~520 px minimum width (or shorter than its minimum height), the compositor keeps the page flush top-left at 1:1 scale and clips the overflowing edge; ibara now maps visible points inside the tile when the other axis agrees, refuses points in the clipped strip before sending input, and replaces the circular "use computer_act on the browser window" refusal with the mismatched sizes and concrete next steps (maximize/widen the window, or use pixel coordinates from a fresh `computer_observe` image).

# 0.3.11

- Keep typing through a web editor that takes the keyboard focus again as it redraws. An input method resends its keymap at each such focus, the desktop's input connection ends, and typing went on only 3 times in one text, so a long caption stopped after a few characters ("ibara typed the first 4 of the 195 characters, then stopped"). Typing now goes on for as long as each interruption lets keys through, counts every key that arrived, and stops only after 3 interruptions in a row that let none through. A stop in a page field says how to add only the rest.
- Add text with characters beyond ASCII where the caret is: `browser_act` `type` without a target, into the page field that has the keyboard. It was refused; the only route replaced the whole field. The page reader confirms a field of the page has the keyboard before anything is sent, so the text is never aimed at the address bar. The refusal of such text typed with `computer_act` now says what each route does.
- Click an option that is inside the window but outside the part of its own scrolling list that shows, such as an hour further down an open time picker. It was refused as covered; the list is now scrolled to it first, without moving the page.
- Send a wheel scroll to its point. `computer_act` `scroll` at a point and `browser_act` `scroll` with an element as its target both scrolled at the window's centre, so the page moved and a list inside it did not.
- Name the limit in the refusal of an `exec` with too many or too long arguments (100 after the program, 4,096 characters each) and which was exceeded. Let `computer_files` `send` leave out `to.host`: a send goes to the computer the agent works from, and a host that names another computer is still refused.
- Say that a window is an X11 app when its input is refused. The desktop's input plugin sends nothing to an X11 window (one shown through Xwayland, such as a Wine or Proton game), and ibara answered a key with "use the pointer instead" and a click with "use keys instead". The refusal now names the cause and what can work: the app's Wayland mode, `computer_exec` or files. Input to X11 windows itself is unchanged.

# 0.3.10

- Clear an existing backlog of ended tasks' workspaces while the computer is idle. In 0.3.9 a pass ran only at status reads and admissions and always started from the first folder, so on a real journal, where each check of a long task takes about 10 ms, a pass removed about ten folders and could spend all its time on the same kept ones. The watchdog now runs a pass every five seconds while no agent holds the computer, and each pass continues where the last one stopped.

# 0.3.9

- Stop repeating a cleanup step the session refused before it started. When the desktop reset could not reopen the browser to retire its saved session, ibara relaunched it every few seconds without end; it now waits as a blocked cleanup, the watchdog tries again on its backoff, and the computer comes back on its own once the step can run.
- Report the session's runtime directory as `storage.runtime`, degraded below a tenth free; name it when a full one stops an app from starting; and, while it is low, remove the logs of shells that have exited, which otherwise stay there until logout.
- Remove a task's workspace seven days after the task ended, or one day after while free disk is below the warning, once none of its jobs is running or unconfirmed and none of its operations is unsettled. Workspaces were never removed: one computer kept 2,349 of them, 13 GB. Published artifacts are separate copies and stay. Each pass stops after 100 ms and a complete pass runs at most every ten minutes, so a backlog clears over several status reads. Policy key `workspace_retention_ms` changes the seven days.
- Keep only the journal copies `ibara rollback` can still use when `ibara update` runs: the one for each kept release and the newest. Every update added a copy and none was removed.

# 0.3.8

- Keep computers answering while the journal retention pass runs. Old task evidence is found through indexes, built once on an existing journal when ibarad starts; on a disk without room for them, ibarad still starts and builds them once there is room. A task whose evidence is gone is not read again, and each pass stops after 100 ms or 1,000 deleted rows outside metadata pressure, so its cost no longer grows with history.
- Close sign-in requests 24 hours after their partial, blocked or interrupted task ended, while running and at startup, so they stop counting as attention. A later task can still continue a request within that time.
- Stop refusing page elements when another frame of the page navigates, such as an advertisement reloading, and keep a page's recent elements usable when its latest read found no controls for a moment. The page reader still checks each element before input.
- Say why a page target was refused: the page or its frame is loading or went elsewhere, the tab lost focus or closed, or which part of the element changed. A browser_act refused this way, or because something covers its target, shows the page as it is now in the text reply too, so the agent need not observe again.
- Refuse a click on a page element while the page, or any frame of it, holds the pointer locked, as a game that captures the mouse does, and say so, instead of sending a press that only the game's own pointer would take. Nothing is sent; Escape releases the pointer.
- Point an agent to browser_act when a web page element's place, as the browser reports it, is outside its window. The browser can misplace page elements, and the page route scrolls an element into view and checks the click.
- Open a bare host and path given to browser_act navigate, such as example.com/page, over https, and localhost or an IP address, such as localhost:8000/report.html, over http. Other schemes are still refused, and the refusal names the accepted forms with an example; for a file:// address it names computer_files and the address bar.
- Tell an agent refused by a busy computer what to do instead: no tool waits for it, status shows which computers are ready, and a begin that names no computer takes one. When every ready computer refuses such a begin, say so for the whole fleet rather than in one computer's words.
- Name the lookalikes of an ambiguous page target and send the agent to a point on a picture, which tells them apart, instead of a query, which cannot. Name what covers a covered page target.
- Report the commit each computer's ibara was built from, marked when its checkout had changes, as `build` in operator status, so the console can show which computers run different builds. Packages built outside a git checkout leave it out.
- Show a computer as Offline in the console only when its status goes unanswered: three reads in a row, the first at least 30 seconds earlier. Any answer, even a refusal, starts the count over, and one answered status or one picture brings the computer back as it is. A late picture keeps the last one with "Busy · picture is late" over it, instead of making the computer Offline or turning the bar red.
- Clear a refused computer's picture and lists in the console again, and clear every picture, request and list when the console loses its access. Since September a call to a removed function stopped this partway, and a card could show "clearWatchAcknowledgment is not defined".
- Say on a computer's card when it runs another ibara version or build than most of the fleet, and name the fleet's build in its System tab. A computer whose ibara reports no build is compared by version only.
- Bring back the quick panel's Dismiss requests, which puts away every request it lists while each stays answerable in the console, with the `visible_requests` and `dismissals_ready` fields of the console's IPC `status` and IPC `dismissRequests`. Releases 0.3.5 to 0.3.7 were built without them. Dismissals still store no request text.

# 0.3.7

- Keep sign-up proposal details out of the saved popup dismissal file. Dismissals store only a fingerprint, and files from earlier versions are converted when the console loads. A damaged entry in that file no longer stops dismissals from working.

# 0.3.6

- Show request popups on the focused monitor and keep unanswered sign-in requests in the badge and quick panel after the popup closes.
- Include all required nested dependencies in the release source archive.

# Unreleased

- Pin and verify the bootstrap installer before execution in maintained README and console sources. Published 0.3.4 assets are unchanged.

# 0.3.4

- Keep private approval, question and sign-in details out of desktop notification process arguments.
- Preserve independently installed Omarchy plugins during setup; fresh installs use the corrected bundled plugin.

# Changelog

## 0.3.3 — 28 October 2026

- Keep browser targets usable across equivalent redraws and recent observations of the same page. Refusals explain what changed; uncertain clicks name the element they reached.
- Recognize editable comboboxes, named options and clickable images. Preserve native select behavior and give clearer hints for unsupported actions.
- Accept unmodified punctuation keys and pixel-sized scroll amounts. Explain frame and scaled-picture coordinate mistakes before input.
- Preserve uncertain key-dispatch receipts when the input backend cannot confirm delivery; a matching page event is not dispatch proof.
- Recognize email-first sign-in dialogs outside login paths, while excluding newsletter and search dialogs.
- Observe fullscreen exit during browser cleanup, with an Escape fallback. The browser still retires through the existing blank-page procedure.
- Remind agents to provide checks that ibara can evaluate when beginning a task.


## 0.3.2 — 24 October 2026

- Check existing browser sessions before requesting login assistance. Declaring sites at task start no longer asks a person or copies cookies; assistance requires an observed authentication control.
- Recover journal capacity through safe maintenance and bounded disk-aware growth, with capacity health in status and doctor.
- Expose recorder health, freshness and bounded error categories. Reduce idle login polling and summarize successful background reads without losing their counts. Upload stays opt-in.
- Preserve the current console-background fix, complete MCP schemas and unsupported NVIDIA preview diagnostics. The Omarchy-native driver experiment is excluded; production input remains Cua.
- Require an explicit destination for opt-in diagnostic uploads and readable packaged plugin sources for desktop setup.
- Published as [ibara 0.3.2](https://github.com/MayberryDT/ibara/releases/tag/v0.3.2).


## Documentation updated on 23 October 2026

- Rewrite the README in plain English, with requirements, installation, agent connection and a first task in order.
- Correct the release download size and browser discovery status. Keep September measurements in a dated reference page and move compositor settings into their own guide.
- Align the README and contribution guide with the maintainer’s policy for reviewing proposed fixes independently.


## Unreleased — 2026-10-14 MCP contract and recovery

- Advertise complete per-tool schemas with strict action/expectation/file variants and coordinate shapes; retain nested validation constraints instead of cross-tool prose pointers.
- Direct unresolved request conflicts to the original operation/task/computer before another intention; preserve exact-ID replay. Unknown tool names return discovery data without dispatch, through both MCP entry paths.
- Verification and reproducible artifact commands: [MCP contract repair](docs/evidence/mcp-contract-recovery.md). This branch does not change installed packages.

## Unreleased — Console Desktop Identity

- Package an `io.zet.ibara` desktop entry and hicolor icons (the ibara mark, plus a symbolic 16-pixel version for bars). The entry opens the console from the app launcher and gives its window ibara's name and icon in window lists that match a shell window's title to an entry, where it showed as Quickshell before: the console is drawn by Omarchy's shell, so its window carries the shell's `org.quickshell` app id.

## 0.1.0-29 — 2026-10-03

- NVIDIA screen encoding is available when you choose ibara in Screen Stream. It is still in testing; Automatic uses Sunshine for NVIDIA and ibara for VA-API. VA-API on the capture GPU stays preferred, followed by NVENC and OpenH264.

## Unreleased — Watching and Person Turns

- Join watches through the own-screen viewer without pausing an agent. Click, scroll, or press a key to start a person’s turn; Hand Back or idle with nothing held lets the same task continue after a fresh observation.
- Add Screen Stream and Hand Back After I Stop For settings, turn status, and automatic Sunshine fallback with its reason. Public releases retain Sunshine by default until own-screen acceptance passes.
- Scale fallback frames with VA VPP before readback, retain the turn across output changes, and release dead viewers after one second without a ping.
- Tie turn answers and viewer counts to their certificates, restore the escape chord after reload, and remove stale bindings on viewer startup.
- Keep sender lifetime under core control; fence revocations before settlement, acknowledge command refusals, and retry fallback after a cooldown. Send video with a bounded set of outstanding streams rather than waiting inline for acknowledgement.
- Build and ship the workspace’s ibara-screen binary alongside the existing fallback programs; retain the uinput rule.
- Install console stop handlers before its socket appears, so a prompt service stop cleans up normally.

## Unreleased — Viewer Hand Back

- Carry expected owner/revision in viewer bundles and accept viewer Hand Back without closing the viewer before the target confirms.

## Unreleased — Signed Update Awareness

- License core under MIT, copyright 2026 Tyler Mayberry. The bundled Sunshine and Moonlight forks remain separate GPL-3.0 programs.
- Reuse the Cua plugin until its source, Hyprland or GCC changes.
- Report remote ibara updates through persistent progress/results; refuse busy/current computers before dispatch and report shell failures or defer until unlock.
- Check the signed channel in the operator daemon at startup and every six hours, with a Settings opt-out and cached version/history. Checks install nothing.
- Make `ibara update --check --json` script-friendly.
- Package the console's loaded-version stamp so it can detect a stale shell without a missing-file warning.
- Take Control removes viewer reading waits and controller setup, reuses H.264 encoder validation, starts screen sharing during agent settlement, and keeps fenced streams and one ticketless viewer warm for bounded intent and return periods. Hand Back closes the window first.

Each release's notes are also in its signed manifest, and the console shows them once after an update, under What's New. Versions are `PKGVER-PKGREL`: all 3 packages (`ibara`, `ibara-stream` and `ibara-view`) always share one version.

## Unreleased

- Added optional Hypoland dispatcher input, clear compositor and input safety
  reasons in doctor and agent status, and virtual-screen setup independent of
  the Cua plugin build.

- Take Control pauses the agent's task and keeps its questions answerable. Hand Back lets the same agent continue. Approvals tied to a held step expire when the person takes control.

- Finished command steps keep the command in task details and record the job's state separately, including failed jobs. Task details read the current state of a running job even before the agent asks for its result.

### Your computers

- A computer's page has a Windows tab that lists its workspaces and the windows on each, and says which agent task opened a window.
- Close a window, or move it to another workspace without changing what the screen shows, from the Windows tab, so windows an agent left behind no longer crowd its next windows into a corner.
- A window the agent at work opened cannot be closed or moved there until its task stops.
- Closing a terminal window asks first, since anything running in it stops. ibara recognizes a terminal by its program, so a program started in a terminal under its own name still counts.
- Closing or moving a window needs the Take Control permission, and each close or move is written in the computer's history.

### Logins

- Let your agents use your logins. Turn on login sharing on the computer you use (in Chromium, Google Chrome, Brave or Brave Origin, with one profile), and an agent at a sign-in page on another of your computers asks for that site's login. You approve once in the console, and ibara copies just that site's login, fresh from your browser, into the agent computer's browser. The agent never sees it.
- Each answer becomes a rule: Share (this computer), Share With All Computers, Don't Share (this time only) or Never Share. Allowed sites are refreshed without asking for agents from your own computers; someone else's agent is asked every time.
- Agents can name the sites a task needs when they begin, and you get one approval for all of them. They are told why a login is waiting (you are away, your browser is closed, you are signed out there) and what to do next, and a site that turns a shared login away is remembered.
- Share With…, Sync Logins and Remove on each computer's Logins tab, and turning sharing off reaches every computer at once. Logins already copied stay until they run out or you remove them.
- A computer that also runs agents can't be the sharing computer yet.
- Login sharing waits for the new browser document before checking sign-in, ignores hidden password fields, honors Share after Remove, and distinguishes incomplete writes and queued removals. The console sees the last result, extension removal result and confirmed sharing targets; replacing a sharing computer stops the old source loop.

## 0.1.0

The first public release.

### Your computers

- A console in Omarchy's bar shows every computer you added as a live picture, with who is using it and what it is doing, attention first.
- The console moves where it matters: a card rises under the pointer and stays clear of the toolbar; a computer that joins your fleet arrives on it; a pairing code shows its match on both screens when someone accepts; Hand Back lets go of your ring around the picture.
- Live pictures are light on Wi-Fi and metered networks: each crosses the network as a JPEG, and a screen that has not changed sends no new picture. Watching a still desktop in the Screen tab sent 24.5 kbit/s; a full picture goes only when something on the screen changes.
- Add Computer lists the computers on your tailnet. Your own computers add each other in one step. Someone else's computer is added when a person there accepts a 6-digit code that both screens show.
- A computer reinstalled with `ibara uninstall --delete-data` can come back: Add Computer shows it with Add Again, which pairs it the same way as the first time (your own computer at once, someone else's with the 6-digit code) and keeps its card instead of adding a second one. Its new SSH host key is never trusted without that. Remove Computer, in a card's ⋯ menu and on the System tab, takes a computer off your fleet, with its pinned host key; Add Computer can add it again. It does not change access on that computer: remove the pairing on its Access tab for that. When the reinstalled computer adds your other computers again, it keeps its old name and account on each of them, instead of a second one such as `desk-2`, also where its first pairing is from before a computer's pairings recorded its Tailscale node.
- Share This Computer lets a friend use a computer for an hour, a day, a week or until you revoke it, with a single-use invite code: Watch, Use with Approval or Take Control.
- Each computer's page has Screen, Activity, Files, Access, System and Settings tabs.
- Take Control opens a viewer with the keyboard, mouse and a shared clipboard. Super+Alt+Escape moves the keyboard between the 2 computers, and files dropped on the viewer are sent. Hand Back lets agents work again unless a person paused them, and never restarts an agent's task by itself; the console says which.
- When ibara restarts on a computer whose Resume agents after a restart setting is off, the console says so and offers Resume, instead of saying the agents resume by themselves.
- Send files by dropping them on a computer, and collect what agents made. A file up to the other computer's limit (250 MB unless changed, and never more than 500 MB through the console) is reported as sent once it arrives whole, however long that computer takes to check it. A bigger file is refused before anything is sent, with its size and the limit. Sizes read in MB and GB counted from the bytes (1 MB is 1,000,000 bytes), the same in the console and in its messages.
- Wake, restart, shut down, sleep and lock computers, and apply your Omarchy theme to every computer at once.
- While you were away shows one line of news per computer when you open the console.
- Starting without the disk password is available on encrypted Omarchy computers, off unless you turn it on.
- A computer agents use never locks them out by itself: ibara turns on Omarchy's Stay Awake when it starts, after setup and after each update, so the screensaver and idle lock no longer start. It stays on after an agent finishes. If you turn it off in Omarchy, ibara turns it on again the next time it starts.
- A locked computer says Locked in the console instead of looking offline, and Take Control works on it: type your password in the viewer to unlock it. Agents still wait until it is unlocked.
- Update ibara or Omarchy on a computer from its System tab, or on every computer from Fleet Actions (Update ibara on All, Update Omarchy on All), with nobody at it and no password. Update ibara installs the newest signed release, checked the same way `ibara update` checks it, and restarts its bar when it finishes. Update Omarchy runs Omarchy's own system update with no questions, where before it opened a window on that computer that waited for its password; the console says when the computer needs a restart to finish, and the System tab shows how the last update went.

### Agents

- Any agent that can use MCP servers connects itself from one prompt: Copy Prompt in Connect an Agent, or `ibara prompt`. The agent adds the `ibara` server, links the ibara skill (installed at `/usr/share/ibara/skills/ibara`, updated with ibara) and adds a short note to its instructions file, so each session knows when to use ibara and how to work well with it.
- 11 tools let an agent begin a task, observe the screen, act on it, use web pages, run commands, move files, wait and finish with an honest account.
- Every step is written down before it runs. A step ibara cannot prove is reported as unknown, never as done.
- An agent is known by a short name and the computer it came from: Codex is `codex@laptop` and Claude Code is `claude@laptop`, instead of their programs' long names. Permissions and tasks an agent had under the long name carry over when ibara updates.
- Resending a request with the same `request_id` and arguments returns the first result and never does it twice, even from a new session. In a new session, an agent can use an id it used before for a new request.
- By default, sending, spending, deleting and access changes ask a person first. An approval covers only the exact step it was given for.
- An approval reads as plain words: who asks, what it wants to do, in which app and on which page or window, why it asks and the task it is for. The exact request is under Details.
- Approvals can be turned off for your own computers' agents: Ask before agents send, spend or delete in Settings (for every computer you manage), on a computer's Settings tab (for that computer) and for one agent in Access. Agents from someone else's computer, such as a friend's you shared with, keep asking. Always Allow on an approval lets that agent do that kind of step on that computer without asking again, for as long as its computer may run agent tasks there; it never overrides Ask First set for the agent's computer. An agent told it need not ask asks ibara, which asks you once (Allow or Not Now); an agent can never change its own rules. Denied steps stay denied, Ask First set for one agent stays, and a step you refused still asks.
- A step waiting for approval cannot be sent again as a new request under a milder effect, however its folder is written or however many questions the agent asks meanwhile. Once a person has answered, the same step asks again each time it is sent, so a denied step never runs without a person and never locks up the window it was in. ibara itself counts a web form's submit button, and Return in a form field, as sending.
- A web page step held for approval still runs once approved, however long the person takes, as long as the page still shows the same element.
- An agent's question shows in the console, where a person answers it with one of the agent's choices, or dismisses it. A question or approval ends with its task's control, so one from an agent that went away no longer waits forever.
- A step waiting for approval tells the agent, in its reply, to wait for the person's answer and then send the same request again, and not to end its turn or ask its own user. Sent again once approved, the step runs once.
- An agent sends a file only to the computer it works from, named by its name or id; any other computer, a destination that is not a full path, or a missing file is refused at once, before anyone is asked to approve it, and the refusal names the computer a send can reach. The send's reply, the file's status and the task's status say that no bytes have moved yet and give the exact `ibara client … fetch` command that moves them; the delivery counts only once that runs or a person saves the file from the console.
- While an agent works you see only its own cursor, never yours beside it. Your own pointer comes back the moment you move the mouse, and the agent's input stops.
- An agent's cursor goes to the text box it is about to type into when that box's place on the screen is known, and shows Cua's typing and key animations while it types or presses keys. Typing and keys never move your pointer, the keyboard focus or the order of windows.
- Agents can type accented letters and other alphabets into web forms. ibara pastes the text and puts your clipboard back, and never reads a password manager's clipboard.
- Agents can use app menus, and Escape closes an open menu.
- Agents can use an app's own popups, such as the rename box Files opens on F2: typing, Return, Escape and clicks on the popup reach it, where before every input was refused until a person closed it. This takes effect at the computer's next sign-in after the update. While another app's popup, a launcher or a drag holds the keyboard and mouse, the agent is told to click items by their accessibility action instead, not to press Escape, which would be refused too.
- An agent's click on a point lands where the picture it read the point from shows it, however many steps came after. When the agent has no picture yet, or the window moved or changed size since, nothing is clicked and the agent is told to take a new picture.
- Agents can click and double-click items that apps offer no accessibility action for, such as a folder in Files or Mousepad's text: ibara clicks the middle of the item with the pointer, as a click on a point. Double and right clicks on an item always go that way. Double-clicking a folder in Files opens it, where before the outcome was unknown.
- Typing goes on when a display is plugged in or unplugged part way through, and a step that stops says exactly how many characters arrived.
- Apps an agent opens keep running, with your unsaved work, when ibara restarts or updates. Finishing a task closes only the windows it opened that you did not use.
- After a network drop, an agent picks up its task as soon as it is back.
- For a few seconds after ibara starts or restarts, an agent is told ibara is starting and to try again, never that a person has the computer. That includes the moment before ibara answers at all: nothing was sent, so the agent may send the same call again. A step cut off by a restart says ibara restarted.
- An agent can check a web page's address even when the browser is not open yet at the start of a task. Status says "no browser open yet" when the browser is simply closed.
- Agents can click, point and type into web pages on a computer with no mouse plugged in. Your own mouse, and a person in Take Control, still take over the moment they move.
- When a way of acting is refused, the agent is told what it can use instead. A web page element that doesn't take an action, such as a click on a text box, says which actions it takes, and for a text box how to type into it.
- Agents can open the file manager (Files) as well as the text editor, terminal and browser.
- Agents can name files, and the folder a command runs in, by their full path: in the task's folder, or anywhere in your home folder except ibara's own folders (its data, settings and keys, `~/.ssh`, and what its services and the page reader start with) and other people's home folders. A path outside those is refused with the folders an agent may use. File checks follow the same rule.
- An agent that also assesses a check ibara verifies itself still finishes in one call: ibara's own result stands, and the reply says the assessment was ignored. When ibara cannot read what the check names, such as text in a terminal, which has no accessibility tree, the agent's assessment decides it instead, and the reply says why, so a finished task can be complete.
- A check that text is on screen finds text anywhere in a web page, read through ibara's page reader, not only what the browser's accessibility tree shows; in other apps it searches every element, not the first 60. A web page address check whose page reader does not answer reconnects it and asks again before saying it could not tell.
- Agents can read the elements of long web pages, such as a Wikipedia article or a GitHub repository page. The page reader took 33 seconds on the Ulm Minster article on a small computer, well past its 6-second limit, and turned every request away until it finished, so the agent was told no tab was available. It now takes about 0.3 seconds there and gives the same elements. The browser installs the new page reader when it next starts.
- The editor agents open is Mousepad with your own settings, so what an agent reads with `gsettings` is what the editor uses. ibara turns off Mousepad's session restore, which also turns off its autosave, so a restore prompt never takes an agent's typing.
- Every ibara command that names a computer takes the same names: the name you gave it, its host, or the id agents see (`cmp_…`) or the one `ibara client --list-computers` shows (`computer_…`). An agent can collect a file with `ibara client --computer Desk fetch …`. A name that fits no computer, or more than one, is refused with each computer's name and ids.

### Installing and updating

- One-line install from GitHub, checked against the release signature and each package's digest.
- `ibara update`, `ibara rollback` and `ibara uninstall`, with the journal backed up before each update.
- When setup, an update or a rollback restarts Omarchy's shell to load a changed bar icon, ibara makes sure the bar comes back: if the new shell closes right away because the old one was slow to exit, ibara starts it again, and it says so plainly if the bar still does not come back.
- `ibara --help` and `ibara help` list the commands a person runs and exit 0, and `ibara --version` prints the installed version. Commands ibara starts itself stay out of the list; `ibara agent-entry --help` and `ibara chrome-host --help` say so, `ibara admin --help` says `ibara admin`, and `ibara control`, which this version does not use, says so.
- `ibara rollback` with no earlier release kept says so in one line, before asking for your password.
- `ibara uninstall` also removes setup's `ibara` and `ibarad` links in `~/.local/bin`, and with `--delete-data` the viewer's settings and cache; it names the 3 packages it removes and says `cua-driver-bin` stays.
- A first install shows only setup's own output: the package no longer says to run `ibara setup` while the installer is about to run it.
- No Node or Python at run time.

## 2026-10-21 — NVIDIA preview probe

Skip the legacy wf-recorder VAAPI encode probe on NVIDIA render nodes and when LIBVA_DRIVER_NAME=nvidia is effective. This avoids the unsupported encode attempt and reported crash notification (#9); NVENC screen capture is unchanged.
