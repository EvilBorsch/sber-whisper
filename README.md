# Sber Whisper Desktop

Cross-platform desktop voice-to-text app (**Windows, macOS, and Linux**) powered locally by **GigaAM-v4 (ONNX)**:

- **GigaAM-v4 ONNX engine** (`gigaam-v4-e2e-rnnt` default for highest RU+EN accuracy with punctuation & capitalization, plus ultra-fast `gigaam-v4-e2e-ctc` option) via `onnx-asr` (`int8` quantized CPU inference ~25–38× real-time, with optional `fp32`/`fp16` and GPU providers)
- **Zero PyTorch & zero `ffmpeg` required** — in-memory `float32` inference with native `gigaam-vad` long-form segmentation and quiet-frame chunking fallback
- **Floating Input Dictation Trigger (Windows / macOS / Linux)** — a subtle translucent Apple-style microphone icon appears beside focused text inputs via native OS Accessibility APIs (Windows UI Automation, macOS `AXUIElement`, Linux AT-SPI2) so you never forget you can dictate; clicking it starts dictation directly into the active field without stealing focus (automatically suppressed on password fields, read-only elements, and ignored apps; right-click dismisses for the current input)
- **Global toggle hotkey** (`Ctrl+G` on Windows/Linux, `Cmd+G` on macOS) with an interactive live Hotkey Recorder in Settings
- **Apple-style Liquid Glass & System Settings UI** — Light & Dark system appearance, Dynamic Island-inspired dictation pill with a 30fps symmetrical 24-bar harmonic waveform, live elapsed timer, click-to-stop, and full `prefers-reduced-motion` support
- **Hardened stability** — pure-Rust `session_id` dictation state machine (`sber-whisper-core`), transparent sidecar crash/sleep recovery, modifier-release wait before pasting (`Ctrl+V` / `Cmd+V`), persistent Linux clipboard ownership, and optional RU+EN filler-word cleanup
- **100% local & private** — no cloud transcription, no telemetry; audio never leaves your machine

## Platform Permissions & Notes
- **Windows:** UI Automation works out of the box. Overlay windows use `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` and physical mixed-DPI positioning so clicking the mic badge never steals focus.
- **macOS:** Runs as a menu-bar app (no Dock icon). Left-click the menu bar icon to open Sber Whisper — if **Accessibility** or **Microphone** access is missing, the window detects it and shows step-by-step instructions with buttons to open the right System Settings pane (access is detected automatically after granting). Right-click the icon for **Settings** / **Quit**. Manual launch opens the window; auto-launch (`--silent`) stays hidden.
- **Linux:** Input-field detection uses **AT-SPI2** (with graceful degradation when disabled). Text insertion supports both **X11** (`enigo`) and **Wayland** (`wtype` or `ydotool`; if neither is installed on Wayland, text is copied to clipboard with a clear notice).

## Stack
- **Desktop shell:** Tauri v2 + Rust (`src-tauri` + pure-Rust `sber-whisper-core`)
- **Frontend:** React 19 + TypeScript + Vite 7 (`popup`, `trigger`, `settings`)
- **ASR sidecar:** Python (`python/asr_service.py`) + `onnx-asr >= 0.13.0` + `onnxruntime` + `sounddevice`
- **Models:** `istupakov/gigaam-v4-onnx` (`gigaam-v4-e2e-rnnt` / `gigaam-v4-e2e-ctc`) + `gigaam-vad` (MIT-licensed GigaAM-v4)

## Prerequisites
- Node.js 20+
- Rust toolchain (stable)
- Python 3.10+ (build machine only; end users install bundled `.exe` / `.dmg` / `.AppImage` / `.deb`)
- **Windows:** Visual Studio 2022 (`Desktop development with C++`) and Windows 10/11 SDK
- **macOS:** Xcode Command Line Tools
- **Linux:** Tauri v2 GTK3/WebKit2GTK dev libraries (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `libxdotool-dev`)

## Quick Start
```bash
make setup
make dev
```

## Build Artifacts
`make release` builds for the current host OS (Windows NSIS `.exe`, macOS `.dmg`, or Linux `.AppImage`/`.deb`) and copies output into `artifacts/releases`:

```bash
make release-win
make release-win-portable
make release-mac
make release-linux
```

Build only the ONNX sidecar:
```bash
# Windows
powershell -ExecutionPolicy Bypass -File scripts/build-sidecar.ps1 -Platform windows

# macOS / Linux
bash scripts/build-sidecar.sh
```

## Settings & Logs
Settings are stored in the OS app config directory as `app_settings.json` (backward-compatible with earlier versions).
Rotating local logs (`app.log` and `asr.log`) are stored in `<app_config_dir>/logs/`.

## Tests
```bash
make test
```

`make test` runs:
1. Frontend Vitest suite (`npm run test`) — popup state machine (`session_id`, loading/error/cancel), hotkey recorder formatting/parsing, smoke checks
2. Python sidecar suite (`unittest tests/python/test_sidecar.py`) — GigaAM-v4 ONNX provider selection, `gigaam-vad` + quiet-frame chunking fallback, RU+EN filler cleanup, `session_id` isolation, 5-band waveform levels, PortAudio recovery, idle unload safety
3. Pure-Rust core tests (`cd src-tauri/core && cargo test`) — `DictationMachine` transitions & cancel-race protection, `AppSettings` validation/migration, `InputTriggerController` filtering, dismiss persistence & mixed-DPI multi-monitor placement
4. Tauri Rust tests (`cd src-tauri && cargo test`)

Windows WebView2 overlay & page-suspension regression:
```bash
cmd /c scripts\windows-test-overlay.cmd
```

## License
MIT License. GigaAM-v4 is released under the MIT License by Salute / AI Sage (`salute-developers/GigaAM`).
