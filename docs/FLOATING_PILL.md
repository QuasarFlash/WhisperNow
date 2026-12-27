# Floating Pill (QuasarFlash Fork Extension)

Self-contained, dependency-injected floating dictation pill added on top of `stephan271c/WhisperNow` so you can start and stop dictation with your mouse and move the pill anywhere on screen — while keeping upstream sync nearly conflict-free.

## Features

- **Mouse click to Start / Stop**: Click the pill once to start recording (`RecordingTrigger::Toggle`), click again to stop and transcribe. Works alongside your configured keyboard hotkey (`Ctrl+Space`, etc.).
- **Drag anywhere**: Grab the grip handle (`⋮⋮`) or drag the main pill (`>= 5px`) to move it anywhere across monitors. Position persists across restarts and clamps cleanly inside visible monitor work areas.
- **Size presets**: Right-click the pill or click `⋯` to switch between **Small** (`164×48`), **Medium** (`240×58`), and **Large** (`320×72`). Resizing stays anchored around the pill's center.
- **Never steals focus**: Window is created non-focusable (`WS_EX_NOACTIVATE` on Windows) so clicking Start/Stop does not steal keyboard focus from the app you are dictating into.
- **Live feedback**: Pulsing listening dot, live audio level bars, elapsed timer, Cancel (`×`) button, and processing spinner.
- **Tray toggle**: Use **Show / Hide Floating Pill** in the system tray menu anytime.
- **Custom Providers & Routers**: See [`docs/CUSTOM_PROVIDERS.md`](CUSTOM_PROVIDERS.md) for modular RBdebian (`llama-server` / `LiteLLM` / `Bifrost`), Ollama, LM Studio, and HTTPS internet provider routing, inline Settings selection, and redacted JSON import/export.

## Architecture & Upstream Sync

All logic lives inside `apps/desktop/src/floating_pill/`:

| File | Responsibility |
| :--- | :--- |
| `config.rs` | `PillSize`, `PillConfig`, `PillConfigStore` trait, `FilePillConfigStore` (`<app_data_dir>/floating_pill.json`) |
| `geometry.rs` | Pure DPI-safe default placement, monitor clamping, center-anchored resize math |
| `mod.rs` | DI `FloatingPillController`, `PillDictationPort` & `PillWindowHost` traits |
| `logs.rs` / `logs.*` | Toggleable bounded 200-entry RAM-only Active Logs ring buffer (`0 B` disk) |
| `providers.rs` / `providers.*` | DI `ProviderRegistry`, `ProviderStore`, `ProviderProbePort`, RBdebian presets, JSON import/export, and `AiCleanup` routing |
| `tauri_host.rs` | Tauri window adapter & custom `wnpill://` URI scheme serving pill/logs/providers UI + same-origin JSON API |
| `pill.html` / `pill.css` / `pill.js` | Embedded pill UI (strict CSP) |
| `tests.rs` | Pure DI unit tests with in-memory fakes |

**Zero edits** were made to:
- `crates/whispernow-domain`, `crates/whispernow-core`, `crates/whispernow-platform`
- `apps/ui`
- `tauri.conf.json`, `tauri.windows.conf.json`, `command_names.rs`, `capabilities/`, `permissions/`

Only 3 tiny upstream hook points are touched:
1. `apps/desktop/src/lib.rs` (register module, `wnpill` protocol, attach, window/exit events, tray action)
2. `apps/desktop/src/gateway/events.rs` (forward state & audio level snapshots)
3. `apps/desktop/src/tray.rs` (`Show / Hide Floating Pill` tray item)

### Syncing with upstream `stephan271c/WhisperNow`

```bash
git fetch upstream
git rebase upstream/master   # or: git merge upstream/master
git push origin master --force-with-lease
```
