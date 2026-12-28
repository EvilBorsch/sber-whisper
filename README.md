# Sber Whisper Desktop

Cross-platform desktop voice-to-text app (**Windows, macOS, and Linux**) powered locally by **GigaAM-v4 (ONNX)**:

- **GigaAM-v4 ONNX engine** (`gigaam-v4-e2e-rnnt` default for highest RU+EN accuracy with punctuation & capitalization, plus ultra-fast `gigaam-v4-e2e-ctc` option) via `onnx-asr` (`int8` quantized CPU inference ~25–38× real-time, with optional `fp32`/`fp16` and GPU providers)
- **Zero PyTorch & zero `ffmpeg` required** — in-memory `float32` inference with native `gigaam-vad` long-form segmentation and quiet-frame chunking fallback
- **Mic button in text fields (Windows / macOS / Linux)**: sits right next to the text cursor and hides while you type. The first click starts dictation without taking focus from the field, and the button itself shows the voice level, the timer, transcription and the result. It never appears in password or read-only fields; right-click hides it for the current field, and the tray menu hides it for the current app
- **Global toggle hotkey** (`Ctrl+G` on Windows/Linux, `Cmd+G` on macOS): press to start, press again to insert, `Esc` to cancel
- **Tray menu**: start or finish dictation, copy one of the last five dictations (kept in memory only), hide the button in the current app, update
- **Automatic updates** from GitHub Releases: a new version downloads in the background and installs while you are not dictating
- **Native look**: light and dark appearance, Russian and English UI chosen by the system language, settings apply at once, `prefers-reduced-motion` support
- **Hardened stability** — pure-Rust `session_id` dictation state machine (`sber-whisper-core`), transparent sidecar crash/sleep recovery, modifier-release wait before pasting (`Ctrl+V` / `Cmd+V`), persistent Linux clipboard ownership, and optional RU+EN filler-word cleanup
- **100% local & private** — no cloud transcription, no telemetry; audio never leaves your machine

## Platform Permissions & Notes
- **Windows:** UI Automation works out of the box. Overlay windows use `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` and physical mixed-DPI positioning so clicking the mic badge never steals focus.
- **macOS:** Runs as a menu-bar app (no Dock icon). Left-click the menu bar icon to open the window, right-click for the menu. The app needs two permissions, **Microphone** and **Accessibility**, and the window guides you through both. If Sber Whisper is not in the system list, the window can show the app in Finder so you can drag it there. If the switch is on but access is still missing, macOS remembers an older build: use "Request again". Builds are not notarized by Apple, so the first launch of a downloaded `.dmg` needs System Settings → Privacy & Security → **Open Anyway**.
- **Linux:** Input-field detection uses **AT-SPI2** (with graceful degradation when disabled). Text insertion supports both **X11** (`enigo`) and **Wayland** (`wtype` or `ydotool`; if neither is installed on Wayland, text is copied to clipboard with a clear notice). Starting the app again opens its settings, so it also works on desktops without a tray. On Wayland an app can neither take a global hotkey nor learn where a field is: bind `sber-whisper --toggle` to a key in the desktop settings (press to start, press again to insert); the mic button works on X11 only.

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
- **Linux:** Tauri v2 GTK3/WebKit2GTK dev libraries (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `libgtk-layer-shell-dev`, `libxdotool-dev`)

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

On macOS every release build is signed with a permanent self-signed certificate (`scripts/with-macos-signing.sh` creates it on first use). macOS ties permissions to the signature, so they survive updates only while the certificate stays the same.

Build only the ONNX sidecar:
```bash
# Windows
powershell -ExecutionPolicy Bypass -File scripts/build-sidecar.ps1 -Platform windows

# macOS / Linux
bash scripts/build-sidecar.sh
```

### Recognizer without the window (Ubuntu 26.04 / Debian 14)
`bash scripts/build-asr-deb.sh` packs the sidecar and the int8 models into `artifacts/sber-whisper-asr_<version>_all.deb`, one file for x86-64 and ARM. Another program starts `sber-whisper-asr` and talks to it with the same JSON lines as the desktop app:

```
> {"command": "set_config", "config": {"live_transcript": true}}
> {"command": "start_recording", "session_id": 1}
< {"event": "recording_started", "session_id": 1}
< {"event": "partial_transcript", "session_id": 1, "text": "Привет, буду"}
> {"command": "stop_and_transcribe", "session_id": 1}
< {"event": "final_transcript", "session_id": 1, "text": "Привет, буду через 10 минут."}
```

`live_transcript` is off by default: the desktop app shows only the final text. The model is unloaded after `model_keepalive_min` minutes without dictation; closing stdin ends the process.

### ARM desktop app from an x86-64 PC (Ubuntu 26.04)
`bash scripts/build-arm64-deb.sh SYSROOT` cross-builds the desktop app without its own sidecar; the package depends on `sber-whisper-asr` from the section above. How to make `SYSROOT` is written in the script.

## Publishing an Update
No GitHub Actions: each OS builds and uploads its own files.

1. Raise `version` in `package.json`, commit and push to `main`.
2. Run `make publish` (or `make publish NOTES=notes.md`) on every OS you want to update, on the same commit. It needs `gh auth login`.

The first run creates a release with the version as its tag, the next ones add files to it. Installed apps read `latest-<os>-<arch>.json` from the latest release every six hours. An OS without a build in the latest release simply sees no update. On Linux only the AppImage updates itself.

**Back up `~/.tauri`.** `sber-whisper.key` signs updates: installed apps reject anything signed with another key, so losing it means everyone has to reinstall by hand. To publish from another computer, copy `sber-whisper.key` and `sber-whisper.key.password` there. The macOS certificate lives in the same folder; losing it only means granting the permissions once more.

## Settings & Logs
Settings are stored in the OS app config directory as `app_settings.json` (backward-compatible with earlier versions).
Rotating local logs (`app.log` and `asr.log`) are stored in `<app_config_dir>/logs/`.

## Tests
```bash
make test
```

`make test` runs:
1. Frontend Vitest suite (`npm run test`) — popup and mic button state machines (`session_id`, loading/error/cancel), hotkey recorder formatting/parsing, smoke checks
2. Python sidecar suite (`unittest tests/python/test_sidecar.py`) — GigaAM-v4 ONNX provider selection, `gigaam-vad` + quiet-frame chunking fallback, RU+EN filler cleanup, `session_id` isolation, 5-band waveform levels, PortAudio recovery, idle unload safety, live transcript, packaged models
3. Pure-Rust core tests (`cd src-tauri/core && cargo test`) — `DictationMachine` transitions & cancel-race protection, `AppSettings` validation/migration, mic button placement and visibility, recent dictations, quiet moments for updates
4. Tauri Rust tests (`cd src-tauri && cargo test`)

Live scenarios that dictate into real Chrome, TextEdit and VS Code windows are separate: see [e2e/README.md](e2e/README.md).

Windows WebView2 overlay & page-suspension regression:
```bash
cmd /c scripts\windows-test-overlay.cmd
```

## License
MIT License. GigaAM-v4 is released under the MIT License by Salute / AI Sage (`salute-developers/GigaAM`).
