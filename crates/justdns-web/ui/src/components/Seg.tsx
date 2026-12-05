import type { ReactNode } from "react";

import styles from "./Seg.module.css";

export interface SegOption<V extends string | number> {
  value: V;
  label: ReactNode;
  /** Optional count badge. */
  count?: number | string;
  /** Monospace label, e.g. Node names. */
  mono?: boolean;
}

/** Segmented control: one pressed button out of a few. */
export function Seg<V extends string | number>({
  options,
  value,
  onChange,
  ariaLabel,
  scroll,
  className,
  disabled,
}: {
  options: SegOption<V>[];
  value: V;
  onChange: (value: V) => void;
  ariaLabel: string;
  /** Scroll sideways instead of wrapping. */
  scroll?: boolean;
  className?: string;
  disabled?: boolean;
}) {
  return (
    <div
      className={[styles.seg, scroll ? styles.scroll : "", className ?? ""].filter(Boolean).join(" ")}
      role="group"
      aria-label={ariaLabel}
    >
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          className={o.mono ? styles.mono : undefined}
          aria-pressed={o.value === value}
          disabled={disabled}
          onClick={() => onChange(o.value)}
        >
          {o.label}
          {o.count != null && <span className={styles.count}>{` ${o.count}`}</span>}
        </button>
      ))}
    </div>
  );
}
