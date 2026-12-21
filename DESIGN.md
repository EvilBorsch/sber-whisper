# Sber Whisper — Design System

## Visual Direction
**Apple Native Liquid Glass & macOS System Settings** — restrained, OS-native clarity across Windows, macOS, and Linux. Zero decorative neon glows, zero nested cards, full Light and Dark system appearance parity (`system` / `light` / `dark`), and strict WCAG AA contrast (>= 4.5:1 for all text, placeholders, and controls).

## Surfaces
1. **Dictation Pill (`index.html` / `src/popup/`)**: Non-focusable floating Liquid Glass capsule anchored at bottom center (`min-height: 44px`, pill radius `999px`). Symmetrical 24-bar Gaussian harmonic waveform (`Waveform.tsx`) rendered via GPU-composited `transform: scaleY()`, tabular-nums live timer, restrained perimeter shimmer during transcription, stroke-drawn checkmark confirmation (`Inserted`), and hover-revealed circular glass actions.
2. **Input Mic Trigger (`trigger.html` / `src/trigger/`)**: `34×34` circular frosted Apple glass button centered inside a `44×44` transparent non-activating window anchored beside the focused text input. Stationary hit target (`.trigger-hit`) with animated inner `.trigger-disc` (`opacity: 0.72` at rest -> `1.0`, `scale(1.06)` and accent hairline on hover; `scale(0.93)` on press).
3. **Settings Window (`settings.html` / `src/settings/`)**: `540×640` macOS System Settings layout with draggable top bar, 3-tab sliding segmented navigation (`General`, `Voice & Model`, `Input Trigger`), grouped inset lists separated by `1px` hairline borders, live keycap `HotkeyRecorder`, iOS/macOS toggle switches, numeric steppers, live GigaAM-v4 status bar, and Accessibility permission indicator.

## Tokens (`src/shared/tokens.css`)
- **Typography**: `-apple-system, BlinkMacSystemFont, "SF Pro Text", "SF Pro Display", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`; `.tabular-nums` for timers, latencies, and steppers.
- **Light Palette**: Canvas `#F5F5F7`, Surface `#FFFFFF`, Text Primary `#1D1D1F`, Text Secondary `#59595E`, Accent `#007AFF`, Accent Fill `#0066D6`, Accent Text `#005EC4`, Liquid Glass `rgba(248, 248, 252, 0.84)` + `blur(28px) saturate(180%)` + top specular hairline `rgba(255, 255, 255, 0.9)`.
- **Dark Palette**: Canvas `#1C1C1E`, Surface `#2C2C2E`, Text Primary `#F5F5F7`, Text Secondary `#AEAEB2`, Accent `#0A84FF`, Accent Fill `#006EE6`, Accent Text `#64B5FF`, Liquid Glass `rgba(22, 22, 26, 0.80)` + `blur(28px) saturate(180%)` + top specular hairline `rgba(255, 255, 255, 0.22)`.
- **Semantic States**: Recording `#FF3B30` / `#FF453A`, Success `#34C759` / `#30D158`, Warning `#FF9500` / `#FF9F0A`, Error `#FF3B30` / `#FF453A`.
- **Motion Grammar**: `--ease-spring: cubic-bezier(0.22, 1, 0.36, 1)`, `--ease-out-expo: cubic-bezier(0.16, 1, 0.3, 1)`, `--ease-standard: cubic-bezier(0.2, 0, 0, 1)`; Operate-mode durations (`150–240ms`), exit faster than entrance (`160ms`), complete `prefers-reduced-motion: reduce` fallback (static resting waveform with no RAF loop, opacity-only transitions, no `:active` scale jitter).
