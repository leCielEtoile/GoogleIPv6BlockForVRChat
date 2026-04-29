# AI Context — Google IPv6 Block Tool for VRChat

## Purpose

Windows GUI tool that selectively blocks outbound IPv6 traffic to Google services while keeping IPv4 intact. Solves VRChat connectivity instability caused by IPv6 routing issues to Google infrastructure.

## Tech Stack

| Concern | Crate / API |
|---|---|
| GUI | `eframe` + `egui` 0.30 |
| Async runtime | `tokio` (multi-thread) |
| HTTP client | `reqwest` (rustls-tls) |
| JSON | `serde` + `serde_json` |
| System tray | `tray-icon` |
| Error types | `thiserror` |
| Win32 APIs | `windows` crate |
| Windows resources | `winres` (build only) |

Target: Windows x64 only. Uses system PowerShell for firewall operations.

## Source Layout

```
src/
  main.rs           — entry point: mutex, UAC elevation, tokio + eframe bootstrap
  app.rs            — GUI (eframe::App), command/event channels, background worker dispatch
  firewall.rs       — Windows Firewall rule CRUD via PowerShell
  google_ip.rs      — fetch & validate IPv6 CIDRs from goog.json
  connection_test.rs — verify block via DNS lookup + TCP connect to google.com over IPv6
  log_manager.rs    — UTC-stamped log files in ./Logs/, rotate keeping newest 4
  tray.rs           — system tray icon (programmatic shield shape), Show/Quit menu
build.rs            — embeds manifest.xml and sets PE metadata via winres
manifest.xml        — UAC requireAdministrator
```

## Architecture

```
GUI thread (eframe)          Background tokio task
     |                               |
     |--AppCommand (mpsc)----------->|
     |                        match cmd {
     |                          Initialize → is_rule_exists() + load_ipv6_ranges()
     |                          Enable     → enable_blocking(ipv6_cache)
     |                          Disable    → disable_blocking()
     |                          Test       → test_ipv6_block()
     |                        }
     |<--AppEvent (mpsc)-------------|
     | ctx.request_repaint()
```

- `AppState` holds all display state; updated only from `poll_events()` at the top of each frame.
- IPv6 CIDR list is fetched once at startup and cached in the worker (`ipv6_cache: Vec<String>`).
- `is_busy = true` while any command is in-flight; buttons are disabled during this period.

## Firewall Management

Implemented in [src/firewall.rs](../src/firewall.rs). Uses `powershell.exe -ExecutionPolicy Bypass -NoProfile -Command` with `CREATE_NO_WINDOW` flag.

- **Rule name**: `"Google IPv6 Block For VRChat"` (constant `RULE_NAME`)
- **Enable**: deletes existing rule first (1 s sleep), then `New-NetFirewallRule` with all validated IPv6 CIDRs as `RemoteAddress`, `Direction Outbound`, `Action Block`
- **Disable**: `Get-NetFirewallRule | Remove-NetFirewallRule`
- **Check**: `Get-NetFirewallRule -ErrorAction SilentlyContinue` → outputs `EXISTS` / `NOT_EXISTS`

## Google IP Ranges

Fetched from `https://www.gstatic.com/ipranges/goog.json` at startup. Only `ipv6Prefix` fields are extracted. Each CIDR is validated with `is_valid_ipv6_cidr()` (parses addr + checks prefix ≤ 128).

## Connection Test

DNS-resolves `google.com:80`, takes the first IPv6 address, attempts `TcpStream::connect` with 3 s timeout. Returns `true` (blocked) if timeout or connection refused.

## Admin / Single-Instance

- `manifest.xml` requests `requireAdministrator` at launch (UAC auto-elevation).
- Runtime check via `OpenProcessToken` + `GetTokenInformation(TokenElevation)`. If not elevated, re-launches via `ShellExecuteW("runas")`.
- Single-instance via Win32 named mutex `"GoogleIPv6BlockForVRChat_Mutex"`.

## System Tray

- Minimizing the window hides it (sends `ViewportCommand::Visible(false)`).
- Tray double-click or "表示" menu item restores the window.
- Tooltip text reflects current block status.
- Icon is a 32×32 programmatic shield shape (no external asset required; `assets/icon.ico` used if present).

## Logging

- Log dir: `./Logs/` (relative to exe).
- File name: `yyyyMMdd_HHmmss_UTC.log` (UTC, manual implementation — no `chrono` dependency).
- Rotation: keeps newest 4 files, deletes the rest on startup.
- `log_error()` exists but is currently unused (`#[allow(dead_code)]`).

## Build

```sh
cargo build                          # debug
cargo build --release                # optimized (lto + strip + panic=abort)
```

Release profile: `opt-level=3`, `lto=true`, `strip=true`, `panic=abort`.

## Known Notes

- README still describes the previous C#/.NET implementation. The codebase has been fully rewritten in Rust; README should be updated to reflect Rust/Cargo build steps.
- No `chrono` crate: date/time formatting is implemented manually in `log_manager.rs`.
- Font loading: tries Windows system fonts in order (BIZ-UDGothic → YuGothic → Meiryo → MS Gothic) to render Japanese UI text.
