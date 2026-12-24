# FloatDeck v0.2.2

Lightweight floating multitasking workspace, app launcher, top-priority window manager, and per-window screenshot tool built with **Rust + Tauri v2**.

- **Author:** HasithWLi
- **Team:** Team Zentynova
- **GitHub:** https://github.com/HasithaLWi/floatdeck

---

## Key Features

- **Single Clean Floating Bubble & Expandable HUD:** Starts as one frameless, always-on-top `64×64` bubble. Drag anywhere on screen or click / press `Alt+Shift+Space` to expand cleanly to **Active**, **Launch**, and **Shots**.
- **Safe Quit & Automatic Reset:** The `✕` button (and tray `Quit FloatDeck`) resets every managed window back to **Normal** (`HWND_NOTOPMOST`), visible, opaque, and clickable before exiting cleanly.
- **Crash-Recovery Journal:** Modified native window handles (with PID verification) are recorded to `%APPDATA%\com.zentynova.floatdeck\active_overrides.json`. If FloatDeck is ever force-closed via Task Manager, the next launch automatically recovers and resets any still-open windows.
- **Normal-by-Default Priority + Maximized Guard:** Launched and attached windows always start as **Normal** (never silently hijacking your screen). If you pin a maximized window to `Pinned` or `Top P1`, FloatDeck unmaximizes and snaps it to a floating card first so it can't block your entire desktop.
- **Detach vs Close:** `Detach` un-pins/resets and stops tracking a window without closing the real app; `×` closes the app.
- **Hybrid App Launcher:** Launch built-in offline mini-apps (`Quick Scratchpad`, `Focus Timer`), external web apps in isolated Tauri `WebviewWindow`s, native desktop apps (strict PID/process matching), Start Menu shortcuts, or attach already-running windows.
- **Per-Window Screenshots:** Capture individual `HWND`s using Win32 `PrintWindow` (`PW_RENDERFULLCONTENT`) cropped to `DWMWA_EXTENDED_FRAME_BOUNDS`, pin captures as floating sticky notes (async WebView2 creation), and reload saved PNGs automatically across restarts.
- **Single-Instance & Bubble Position Persistence:** Saves main bubble coordinates in `workspace_state.json` and prevents duplicate running instances.

## Global Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt + Shift + Space` | Toggle FloatDeck HUD expand / collapse |
| `Alt + Shift + S` | Capture screenshot of the top visible managed window |
| `Alt + Shift + R` | Reset All (un-pin, un-hide, disable Ghost mode, reset opacity) |

If a hotkey is already reserved by another app, the HUD footer displays a `⚠ Hotkey` indicator with the conflicting combo on hover.

## Development & Build

```powershell
# Install dependencies
npm.cmd install

# Run frontend type-check & build
npm.cmd run build

# Run Rust unit tests (inside src-tauri on MinGW GNU paths with spaces)
Set-Location src-tauri; cargo test

# Run in dev mode
npx.cmd tauri dev

# Build release executable (without installer)
npx.cmd tauri build --no-bundle
```

> **Note for MinGW GNU (`x86_64-pc-windows-gnu`) users:** GNU `windres` fails if the Cargo `target-dir` contains spaces. Set `CARGO_TARGET_DIR` to a space-free path (or configure a local `src-tauri/.cargo/config.toml`).

## Manual GitHub Release

Run the **Manual Release** workflow from the repository's **Actions** tab (`.github/workflows/release.yml`), choose your release tag (default `v0.2.2`), and toggle `draft` / `prerelease` as needed. It runs unit tests on `windows-latest`, builds the Windows NSIS installer via `tauri-apps/tauri-action@v1`, and publishes the release assets.
