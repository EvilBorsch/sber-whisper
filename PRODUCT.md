# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Russian- and English-speaking desktop users (developers, writers, everyday knowledge workers) on Windows, macOS, and Linux who want fast, private voice dictation into any text field without leaving their current application.

## Product Purpose

Sber Whisper converts spoken Russian and English into clean, punctuated text locally on the user's machine and inserts it directly at the active cursor — triggered either via a global hotkey or a subtle translucent microphone button that appears beside any focused text input. Success means near-instant transcription, zero lost words, zero stolen focus, and an interface that feels as calm and native as an Apple OS system overlay.

## Positioning

100% local, zero-cloud desktop voice dictation powered by Sber's GigaAM-v4 (Zapformer ONNX) with native cross-platform input-field detection (Windows UI Automation, macOS Accessibility, Linux AT-SPI2) and automatic filler-word cleanup.

## Operating Context

Lives silently in the system tray / menu bar while the user works in browsers, IDEs, messengers, terminals, and documents under both light and dark desktop themes. Three surfaces: a compact non-focusable bottom dictation pill, a tiny translucent floating microphone trigger anchored beside the active text input, and a native-feeling Settings window opened on demand.

## Capabilities and Constraints

- Local ONNX Runtime inference (`gigaam-v4-e2e-rnnt` default, `gigaam-v4-e2e-ctc` fast option, `gigaam-vad` long-form).
- Tauri v2 desktop shell + React 19 + TypeScript; popup and trigger windows are transparent, frameless, always-on-top, and strictly non-focusable.
- Must support Windows, macOS, and Linux seamlessly.
- Must preserve `.shell` (`is-visible`, `is-hidden`) and `.pill` DOM hooks used by the Windows WebView2 lifecycle regression suite.

## Brand Commitments

- Name: **Sber Whisper**.
- Pinned aesthetic direction (user-requested): **Apple design language** — refined translucent glass materials, crisp hairline borders, authentic macOS System Settings & Dynamic Island restraint, purposeful spring motion, full Light and Dark system appearance support.

## Product Principles

- **Invisible until invited:** Never steal focus, never interrupt typing, recede immediately after insertion.
- **Tactile clarity:** Every recording, loading, transcribing, success, and error state is legible in a glance.
- **Local speed first:** Sub-second recognition and zero-jank animations on everyday hardware.
- **Native craft across OSes:** Feels built into the operating system, never like a web page pasted onto the desktop.

## Accessibility & Inclusion

- Full keyboard navigation and visible focus rings in Settings.
- Respects `prefers-reduced-motion` across all animations while preserving clear state transitions.
- Contrast >= 4.5:1 for all readable text in both Light and Dark modes.
- Suppresses input-focus trigger on password fields and read-only controls.
