import React from "react";

export function Row({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="setting-row">
      <div className="setting-meta">
        <span className="setting-label">{label}</span>
        {hint && <span className="setting-hint">{hint}</span>}
      </div>
      {children}
    </div>
  );
}

export function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="section-block">
      <h2 className="section-title">{title}</h2>
      <div className="settings-group">{children}</div>
    </section>
  );
}

export function Switch({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="switch">
      <input
        type="checkbox"
        role="switch"
        aria-label={label}
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span className="switch-track" aria-hidden="true" />
    </label>
  );
}

export function Segment<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div className="segment-control" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          className={`segment-option ${value === option.value ? "is-selected" : ""}`}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

// Набранное число применяется по Enter или уходу с поля, чтобы «1» на пути к «15» не сохранялось.
export function Stepper({
  label,
  unit,
  value,
  min,
  max,
  onChange,
}: {
  label: string;
  unit: string;
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = React.useState<string | null>(null);

  const commitDraft = () => {
    const typed = Number.parseInt(draft ?? "", 10);
    setDraft(null);
    if (Number.isFinite(typed)) {
      const next = Math.max(min, Math.min(max, typed));
      if (next !== value) {
        onChange(next);
      }
    }
  };

  return (
    <div className="stepper-wrap">
      <div className="stepper">
        <button
          type="button"
          className="stepper-btn"
          aria-label={`${label}: −1`}
          disabled={value <= min}
          onClick={() => onChange(value - 1)}
        >
          −
        </button>
        <input
          type="text"
          inputMode="numeric"
          className="stepper-input tabular-nums"
          aria-label={`${label}, ${unit}`}
          value={draft ?? value}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commitDraft}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              commitDraft();
            }
          }}
        />
        <button
          type="button"
          className="stepper-btn"
          aria-label={`${label}: +1`}
          disabled={value >= max}
          onClick={() => onChange(value + 1)}
        >
          +
        </button>
      </div>
      <span className="stepper-unit">{unit}</span>
    </div>
  );
}
