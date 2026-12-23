# FloatDeck v0.2.1

Lightweight floating multitasking workspace, app launcher, top-priority window manager, and per-window screenshot tool built with **Rust + Tauri v2**.

- **Author:** HasithWLi
- **Team:** Team Zentynova
- **GitHub:** https://github.com/HasithaLWi/floatdeck

---

## Key Features

- **Floating Mini-Bubble & Expandable HUD:** Starts as a frameless, always-on-top `64×64` bubble. Drag anywhere on screen or click / press `Alt+Shift+Space` to expand.
- **Separate Floating Icons for HUD Tabs:** Click `↗` on **Active**, **Launch**, or **Shots** to pop out an independent floating tab bubble (`Click`: open HUD directly on that tab, `Drag`: reposition, `Right-click`: dock back).
- **Explicit Quit & Safe Restore:** Use the `✕` button in the HUD header (or `Quit FloatDeck` in the system tray). If any native window is hidden or in click-through Ghost mode, FloatDeck prompts before restoring them and exiting cleanly.
- **Hybrid App Launcher:** Launch built-in offline mini-apps (`Quick Scratchpad`, `Focus Timer`), external web apps in isolated Tauri `WebviewWindow`s, native desktop apps, Start Menu shortcuts, or attach already-running windows.
- **Priority Tiers & Ghost Mode:** Stack windows across `Normal`, `Pinned`, and `High (P1)` using event-driven Win32 `SetWinEventHook` enforcement, adjust opacity, snap to work-area layouts, or toggle click-through Ghost mode.
- **Detach vs Close:** Use `Detach` to stop tracking a window without closing the real app, or `×` to send `WM_CLOSE`.
- **Per-Window Screenshots:** Capture individual `HWND`s using Win32 `PrintWindow` (`PW_RENDERFULLCONTENT`) cropped to `DWMWA_EXTENDED_FRAME_BOUNDS`, pin captures as floating sticky notes, and reload saved PNGs automatically across restarts.
- **Workspace Persistence & Single-Instance:** Saves bubble coordinates, detached tab icons, and per-app priority/opacity rules to `%APPDATA%\com.zentynova.floatdeck\workspace_state.json`, and prevents duplicate running instances.

## Global Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Alt + Shift + Space` | Toggle FloatDeck HUD expand / collapse |
| `Alt + Shift + S` | Capture screenshot of the top visible managed window |
| `Alt + Shift + R` | Panic Restore All (un-hide windows, disable Ghost mode, reset opacity) |

If a hotkey is already reserved by another app, the HUD footer displays a `⚠ Hotkey` indicator with the conflicting combo on hover.

## Development & Build

### Prerequisites
- Node.js 22+
- Rust stable toolchain (MSVC recommended; MinGW GNU supported)

### Commands
```powershell
# Install dependencies
npm.cmd install

# Run frontend type-check & build
npm.cmd run build

# Run Rust unit tests
cargo test --manifest-path src-tauri/Cargo.toml

# Run in dev mode
npx.cmd tauri dev

# Build release executable (without installer)
npx.cmd tauri build --no-bundle
```

> **Note for MinGW GNU (`x86_64-pc-windows-gnu`) users:** GNU `windres` fails if the Cargo `target-dir` contains spaces. Set `CARGO_TARGET_DIR` to a space-free path (or configure a local `src-tauri/.cargo/config.toml`).

## Manual GitHub Release

Run the **Manual Release** workflow from the repository's **Actions** tab (`.github/workflows/release.yml`), choose your release tag (default `v0.2.1`), and toggle `draft` / `prerelease` as needed. It runs unit tests on `windows-latest`, builds the Windows NSIS installer via `tauri-apps/tauri-action@v1`, and publishes the release assets.
