# AI Context — Google IPv6 Block Tool for VRChat

## Purpose

Windows GUI tool that selectively blocks outbound IPv6 traffic to Google services while keeping IPv4 intact. Solves VRChat connectivity instability caused by IPv6 routing issues to Google infrastructure.

## Tech Stack

| Concern | Crate / API |
|---|---|
| GUI | `gpui` + `gpui_platform_windows` 0.3.0 (pinned with `=`; pre-1.0, releases can break the API) |
| Async runtime | `tokio` (multi-thread) |
| HTTP client | `reqwest` 0.13 (`rustls` feature: aws-lc-rs, Windows certificate store) |
| JSON | `serde` + `serde_json` |
| System tray | `tray-icon` 0.28 |
| Error types | `thiserror` |
| Win32 APIs | `windows` 0.101 (gpui uses its own 0.62; share `HWND` via `raw-window-handle`) |
| Windows resources | `winres` (build only) |

Target: Windows x64 only. Uses system PowerShell for firewall operations.

## Source Layout

```
src/
  main.rs           — entry point: mutex, UAC elevation, tokio + gpui bootstrap
  app.rs            — GUI (`AppView: gpui::Render`), command/event channels, background worker dispatch, tray hide/restore
  state.rs          — blocking state machine (`Status`, `Blocking`, `Operation`); no gpui/OS dependency, unit-tested
  launch.rs         — portable exe vs. autostart copy; decides the data folder
  autostart.rs      — logon task in Task Scheduler, exe copy under Program Files
  system.rs         — known folders, PowerShell runner and quoting
  firewall.rs       — Windows Firewall rule CRUD via PowerShell
  google_ip.rs      — fetch & validate IPv6 CIDRs from goog.json
  connection_test.rs — verify block via DNS lookup + TCP connect to google.com over IPv6
  update_check.rs   — compare the running version with the latest GitHub Release; open the download page
  log_manager.rs    — UTC-stamped log files in `Logs/` next to the exe, with rotation
  tray.rs           — system tray icon (programmatic shield shape), Show/Quit menu
build.rs            — embeds manifest.xml and sets PE metadata via winres; version comes from `APP_VERSION` (set from the tag by build.yml), `0.0.0` otherwise
manifest.xml        — UAC requireAdministrator
```

## Architecture

```
GUI thread (gpui)            Background tokio task
     |                               |
     |--AppCommand (mpsc)----------->|
     |                        match cmd {
     |                          Initialize → current_blocking() + load_ipv6_ranges() + update_ranges()
     |                          Run(Enable)  → enable_blocking(ipv6_cache)
     |                          Run(Disable) → disable_blocking()
     |                          Run(Test)    → test_ipv6_block()
     |                        }
     |<--AppEvent (mpsc)-------------|
     | cx.notify()
```

- `AppState` holds all display state; updated only from `handle_event()`, which a gpui foreground task calls for each received event.
- IPv6 CIDR list is fetched at startup (or on the first enable) and cached in the worker (`ipv6_cache: Vec<Ipv6Cidr>`).
- `Status` encodes both progress and blocking state; buttons and the VRChat watcher can only start an `Operation` that `Status` returns.
- `VRChatLink` keeps VRChat changes detected while busy and applies the latest state once idle. Without a pending change it never acts, so manual toggles are respected.
- An operation started by `VRChatLink` that fails is retried up to 5 times. A manual toggle cancels the pending retry.
- Missing IP ranges do not fail initialization: an existing block must stay removable offline. Enabling fetches them again.
- A failed initialization (firewall state unknown) retries automatically with increasing delay (10 s to 10 min); the toggle button becomes "再試行".

## Firewall Management

Implemented in [src/firewall.rs](../src/firewall.rs). Uses `system::run_powershell`, which runs the system `powershell.exe -ExecutionPolicy Bypass -NoProfile -Command` with `CREATE_NO_WINDOW` flag. Start system programs by full path only: an elevated process must not search the exe folder or `PATH`. PowerShell runs with a fixed environment and module path, because user-controlled variables (`COR_PROFILER`, `PSModulePath`) and modules would otherwise run elevated.

- **Rule name**: `"Google IPv6 Block For VRChat"` (constant `RULE_NAME`)
- **Enable**: deletes existing rule first (1 s sleep), then `New-NetFirewallRule` with all validated IPv6 CIDRs as `RemoteAddress`, `Direction Outbound`, `Action Block`
- **Update**: on startup with an existing rule, `Set-NetFirewallRule -RemoteAddress` replaces the ranges without a gap
- **Disable**: removes the rule, then confirms that it is gone
- **Check**: `Get-NetFirewallRule -ErrorAction SilentlyContinue` → outputs `EXISTS` / `NOT_EXISTS`

## Google IP Ranges

Fetched from `https://www.gstatic.com/ipranges/goog.json` at startup. Only `ipv6Prefix` fields are extracted. Each CIDR is parsed into `Ipv6Cidr` (addr + prefix ≤ 128); firewall functions accept only this type, so no raw string reaches PowerShell.

## Connection Test

DNS-resolves `google.com:80`, takes the first IPv6 address, attempts `TcpStream::connect` with 3 s timeout. A timeout or a refusal means blocked; no IPv6 address or no route means the line has no IPv6, so the block cannot be checked.

## Admin / Single-Instance

- Keep `gpui_platform_windows` at `default-features = false`: its default `windows-manifest` feature embeds an `asInvoker` manifest that conflicts with `manifest.xml`.
- `manifest.xml` must declare Common Controls v6; gpui imports `TaskDialogIndirect`, which only exists there.
- `manifest.xml` requests `requireAdministrator` at launch (UAC auto-elevation).
- Runtime check via `OpenProcessToken` + `GetTokenInformation(TokenElevation)`. If not elevated, re-launches via `ShellExecuteW("runas")`.
- Single-instance via Win32 named mutex `"GoogleIPv6BlockForVRChat_Mutex"`.

## System Tray

- Minimizing the window hides it. gpui cannot hide a window on Windows, so `app.rs` calls `ShowWindowAsync(SW_HIDE / SW_RESTORE)` directly.
- Tray and menu events are pushed to the GUI through a channel, so they arrive even while the window is hidden.
- Tray double-click or "表示" menu item restores the window.
- Tooltip text reflects current block status.
- Icon is a 32×32 programmatic shield shape (no external asset required; `assets/icon.ico` used if present).

## Portability

- The app is portable: settings and logs go next to the exe, and nothing else on the machine is written except the firewall rule. Anything that writes elsewhere must be opt-in, shown in the window, and undone when turned off.
- Autostart is the only opt-in of this kind. `requireAdministrator` apps cannot start from the `Run` key, so it registers an elevated logon task. The task skips UAC, so it must not point at a user-writable exe; the exe is copied to `%ProgramFiles%\GoogleIPv6BlockForVRChat`.
- The copy receives the original folder as `--data-dir` and keeps using its settings and logs. If that folder is gone, the copy offers to remove the registration instead of recreating it.
- The task itself is the source of truth; `settings.json` does not store the autostart state. Starting a portable exe refreshes the task of its own folder (new version), takes over when the registered folder is gone (moved), and migrates the `Run` value of v2.0.0. Tasks of another existing folder, another user, or disabled in Task Scheduler are left alone.
- The exe stays open without write/delete sharing, so the content copied to Program Files is the one that UAC approved.
- Registration is refused when UAC was approved with another account: the task would run at that account's logon.
- A running copy cannot be deleted, so turning autostart off from it renames the file and deletes it at the next Windows restart.

## Logging

- Log dir: `Logs/` next to the exe, regardless of the working directory.
- File name: `yyyyMMdd_HHmmss_UTC.log` (UTC, manual implementation — no `chrono` dependency).
- Rotation: keeps the current file and the newest 4 older ones, deletes the rest on startup.
- The folder is user-writable while the app is elevated: a linked `Logs` is not used, existing files are never opened for writing, and only names this app generates are deleted.

## Build

```sh
cargo build                          # debug
cargo build --release                # optimized (lto + strip + panic=abort)
```

Release profile: `opt-level=3`, `lto=true`, `strip=true`, `panic=abort`.

## Update Check

- Queries the GitHub `releases/latest` API at startup, every 24 hours, and on demand. Runs outside the command worker, so it never blocks firewall operations.
- Automatic failures are only logged; manual failures are shown in the window.
- A newer version found automatically raises a Windows notification once, through tray-icon's own icon (`TRAY_ICON_ID` in `tray.rs` depends on tray-icon internals and is covered by a test).
- Never downloads or replaces the exe: auto-merge and auto-release already run without review, so installing stays a user action.
- The download page opens via `explorer.exe` so the browser does not inherit administrator rights.
- Development builds (`0.0.0`) skip the automatic check.

## Policies

- Versioning and releases: [RELEASING.md](RELEASING.md)
- Dependency updates and GitHub Actions lock file: [DEPENDENCIES.md](DEPENDENCIES.md)
- Supported versions and vulnerability reports: [SECURITY.md](../SECURITY.md)

## Known Notes

- No `chrono` crate: date/time formatting is implemented manually in `log_manager.rs`.
- Font: picks the first installed family of BIZ UDGothic → Yu Gothic UI → Meiryo UI → MS UI Gothic.
