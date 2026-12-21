import React from "react";

const BAR_COUNT = 24;
const MIN_SCALE = 0.14;

// Гауссова огибающая от центра к краям делает волну симметричной и спокойной.
const ENVELOPE = Array.from({ length: BAR_COUNT }, (_, i) => {
  const center = (BAR_COUNT - 1) / 2;
  const normalized = (i - center) / (BAR_COUNT / 2);
  return 0.28 + 0.72 * Math.exp(-2.3 * normalized * normalized);
});

interface WaveformProps {
  mode: "listening" | "transcribing";
  level: number;
  bands?: number[];
  active: boolean;
}

export function Waveform({ mode, level, bands, active }: WaveformProps) {
  const barRefs = React.useRef<(HTMLSpanElement | null)[]>([]);
  const valuesRef = React.useRef<number[]>(Array<number>(BAR_COUNT).fill(MIN_SCALE));
  const inputRef = React.useRef<{ level: number; bands?: number[]; mode: "listening" | "transcribing" }>({
    level,
    bands,
    mode,
  });
  inputRef.current = { level, bands, mode };

  React.useEffect(() => {
    if (!active) {
      return;
    }

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    // При reduced-motion в состоянии распознавания рисуем статичную огибающую один раз без 60fps-цикла.
    if (reducedMotion && mode === "transcribing") {
      const values = valuesRef.current;
      for (let i = 0; i < BAR_COUNT; i++) {
        const scale = MIN_SCALE + 0.24 * ENVELOPE[i];
        values[i] = scale;
        const node = barRefs.current[i];
        if (node) {
          node.style.transform = `scaleY(${scale.toFixed(3)})`;
          node.style.opacity = (0.48 + scale * 0.52).toFixed(2);
        }
      }
      return;
    }

    let frameId = 0;
    let lastTime = performance.now();

    const tick = (now: number) => {
      const dt = Math.min((now - lastTime) / 1000, 0.05);
      lastTime = now;

      const { level: currentLevel, bands: currentBands, mode: currentMode } = inputRef.current;
      const values = valuesRef.current;
      const center = (BAR_COUNT - 1) / 2;
      const phase = now * 0.0046;

      for (let i = 0; i < BAR_COUNT; i++) {
        let target: number;
        const dist = Math.abs(i - center) / center;

        if (currentMode === "transcribing") {
          const wave = 0.5 + 0.5 * Math.sin(phase - i * 0.42);
          target = MIN_SCALE + (0.14 + wave * 0.52) * ENVELOPE[i];
        } else {
          // Симметричное отображение 5 частотных полос: низкие частоты ближе к центру, высокие к краям.
          let bandEnergy = currentLevel;
          if (currentBands && currentBands.length > 0) {
            const bandPos = dist * (currentBands.length - 1);
            const lowIdx = Math.floor(bandPos);
            const highIdx = Math.min(currentBands.length - 1, lowIdx + 1);
            const frac = bandPos - lowIdx;
            const interpolated =
              currentBands[lowIdx] * (1 - frac) + currentBands[highIdx] * frac;
            bandEnergy = interpolated * 0.72 + currentLevel * 0.28;
          }

          const clamped = Math.max(0, Math.min(1, bandEnergy));
          const harmonic = reducedMotion
            ? 1
            : 0.86 + 0.14 * Math.sin(phase * 1.35 + i * 0.7);
          const resting = reducedMotion ? 0.03 : 0.04 * (0.5 + 0.5 * Math.sin(phase * 0.6 + i * 0.5));
          target = Math.min(1, MIN_SCALE + (clamped * 0.86 * harmonic + resting) * ENVELOPE[i]);
        }

        // Быстрая атака и мягкое затухание без дёргания.
        const rate = target > values[i] ? 19 : 11;
        const alpha = reducedMotion ? 0.35 : 1 - Math.exp(-rate * dt);
        values[i] += (target - values[i]) * alpha;

        const node = barRefs.current[i];
        if (node) {
          node.style.transform = `scaleY(${values[i].toFixed(3)})`;
          if (currentMode === "transcribing") {
            const opacity = 0.48 + values[i] * 0.52;
            node.style.opacity = opacity.toFixed(2);
          } else {
            const opacity = 0.42 + Math.min(0.58, values[i] * 0.7);
            node.style.opacity = opacity.toFixed(2);
          }
        }
      }

      frameId = window.requestAnimationFrame(tick);
    };

    frameId = window.requestAnimationFrame(tick);
    return () => {
      window.cancelAnimationFrame(frameId);
    };
  }, [active, mode]);

  return (
    <div className="waveform" aria-hidden="true">
      {ENVELOPE.map((_, i) => (
        <span
          key={i}
          className="waveform-bar"
          ref={(el) => {
            barRefs.current[i] = el;
          }}
        />
      ))}
    </div>
  );
}
