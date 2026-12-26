# Sber Whisper — Design System

## Visual Direction
**Apple Native Liquid Glass & macOS System Settings** — restrained, OS-native clarity across Windows, macOS, and Linux. Zero decorative neon glows, zero nested cards, full Light and Dark system appearance parity (`system` / `light` / `dark`), and strict WCAG AA contrast (>= 4.5:1 for all text, placeholders, and controls).

## Surfaces
1. **Dictation Pill (`index.html` / `src/popup/`)**: Non-focusable floating Liquid Glass capsule anchored at bottom center (`min-height: 44px`, pill radius `999px`). Symmetrical 24-bar Gaussian harmonic waveform (`Waveform.tsx`) rendered via GPU-composited `transform: scaleY()`, tabular-nums live timer, restrained perimeter shimmer during transcription, stroke-drawn checkmark confirmation (`Inserted`), and hover-revealed circular glass actions.
2. **Mic Button (`trigger.html` / `src/trigger/`)**: `24×24` disc inside a `32×32` transparent non-activating window at the right edge of the focused field: vertically centered in single-line fields, at the bottom in multi-line ones, outside fields narrower than `120px`. Hidden while the user types, back after a 1 s pause. During a dictation it started, it grows to the left into a `116×24` capsule (five level bars, timer, stop), then `52×24` dots, then a checkmark for 0.9 s. The background is opaque because the app underneath can be light or dark. Window sizes live in `src-tauri/src/overlay.rs` and must match `trigger.css`.
3. **Settings Window (`settings.html` / `src/settings/`)**: `540×560` macOS System Settings layout with a draggable top bar and three tabs (General, Recognition, Button). Changes apply immediately, there is no Save button; a rejected change rolls back and shows the reason at the top. Without macOS permissions the window shows only the permission screen.

The pill is for dictation started from the keyboard or the menu, for model downloads and for errors. Dictation started from the button does not open it.

## Language
Texts are written in place as `tr("по-русски", "in English")`, in both TypeScript and Rust. The system language decides. Errors tell the user what to do; technical details go to `app.log`.

## Tokens (`src/shared/tokens.css`)
- **Typography**: `-apple-system, BlinkMacSystemFont, "SF Pro Text", "SF Pro Display", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`; `.tabular-nums` for timers, latencies, and steppers.
- **Light Palette**: Canvas `#F5F5F7`, Surface `#FFFFFF`, Text Primary `#1D1D1F`, Text Secondary `#59595E`, Accent `#007AFF`, Accent Fill `#0066D6`, Accent Text `#005EC4`, Liquid Glass `rgba(248, 248, 252, 0.84)` + `blur(28px) saturate(180%)` + top specular hairline `rgba(255, 255, 255, 0.9)`.
- **Dark Palette**: Canvas `#1C1C1E`, Surface `#2C2C2E`, Text Primary `#F5F5F7`, Text Secondary `#AEAEB2`, Accent `#0A84FF`, Accent Fill `#006EE6`, Accent Text `#64B5FF`, Liquid Glass `rgba(22, 22, 26, 0.80)` + `blur(28px) saturate(180%)` + top specular hairline `rgba(255, 255, 255, 0.22)`.
- **Semantic States**: Recording `#FF3B30` / `#FF453A`, Success `#34C759` / `#30D158`, Warning `#FF9500` / `#FF9F0A`, Error `#FF3B30` / `#FF453A`.
- **Motion Grammar**: `--ease-spring: cubic-bezier(0.22, 1, 0.36, 1)`, `--ease-out-expo: cubic-bezier(0.16, 1, 0.3, 1)`, `--ease-standard: cubic-bezier(0.2, 0, 0, 1)`; Operate-mode durations (`150–240ms`), exit faster than entrance (`160ms`), complete `prefers-reduced-motion: reduce` fallback (static resting waveform with no RAF loop, opacity-only transitions, no `:active` scale jitter).
