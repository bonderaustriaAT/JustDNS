// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { trapTab } from "../lib/focus";
import { useI18n } from "../lib/i18n";
import styles from "./UpdateFocus.module.css";

export type SegmentState = "done" | "now" | "todo" | "failed";

/** One ring segment: a step of this node or a node of the cluster. */
export interface FocusSegment {
  key: string;
  label: string;
  state: SegmentState;
  /** Short suffix next to the label, e.g. a duration. */
  detail?: string;
}

export type FocusOutcome =
  | { kind: "running" }
  | { kind: "done"; reloadInSecs: number }
  | { kind: "failed"; message: string };

/** m:ss */
export function formatDuration(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

/** Short duration for done steps: "4 s", "1:12". */
export function shortDuration(ms: number): string {
  const secs = Math.max(0, Math.round(ms / 1000));
  return secs < 60 ? `${secs} s` : formatDuration(ms);
}

/** Start time per step index, recorded on change. */
export function useStepTimes(step: number, active: boolean) {
  const times = useRef<number[]>([]);
  if (!active) times.current = [];
  else if (times.current[step] === undefined) {
    const now = Date.now();
    for (let i = 0; i <= step; i += 1) if (times.current[i] === undefined) times.current[i] = now;
  }
  return times.current;
}

/** 1 s tick while mounted. */
function useNow(on: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [on]);
  return now;
}

/** No space before a lone punctuation tail. */
function joinTail(tail: string): string {
  return /^[.!]/.test(tail) ? tail : ` ${tail}`;
}

const R = 210;
const GAP = 6;

/** Full-screen update view: segmented ring, step counter, times, side panels.
 *  Minimizes to a pill; Esc minimizes. */
export function UpdateFocus({
  scope,
  badge,
  target,
  segments,
  kicker,
  current,
  currentLabel,
  hint,
  startedMs,
  stepStartedMs,
  outcome,
  note,
  onReloadNow,
  onClose,
  pillText,
  children,
}: {
  scope: "node" | "cluster";
  /** Channel badge after the eyebrow, e.g. "Beta". */
  badge?: string;
  target: string;
  segments: FocusSegment[];
  kicker: string;
  /** 1-based position shown in the center. */
  current: number;
  currentLabel: string;
  /** Typical duration of the current step. */
  hint?: string;
  startedMs: number;
  stepStartedMs?: number;
  outcome: FocusOutcome;
  note: string;
  onReloadNow: () => void;
  onClose: () => void;
  pillText: string;
  children?: ReactNode;
}) {
  const { t } = useI18n();
  const titleId = useId();
  const [minimized, setMinimized] = useState(false);
  const running = outcome.kind === "running";
  const now = useNow(running);
  const [endedMs, setEndedMs] = useState<number | null>(null);
  useEffect(() => {
    if (!running && endedMs === null) setEndedMs(Date.now());
  }, [running, endedMs]);
  const totalMs = (endedMs ?? now) - startedMs;
  const actionRef = useRef<HTMLButtonElement>(null);
  const pillRef = useRef<HTMLButtonElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  // Result always shows in full.
  useEffect(() => {
    if (!running) setMinimized(false);
  }, [running]);

  // Focus back to where it was when the view goes away.
  useEffect(() => {
    const restoreTo = document.activeElement as HTMLElement | null;
    return () => {
      if (restoreTo?.isConnected) restoreTo.focus();
    };
  }, []);

  useEffect(() => {
    if (minimized) {
      pillRef.current?.focus();
      return;
    }
    actionRef.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        if (running) setMinimized(true);
        else if (outcome.kind === "failed") onCloseRef.current();
        return;
      }
      if (stageRef.current && trapTab(stageRef.current, event)) event.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
    };
  }, [minimized, running, outcome.kind]);

  const n = Math.max(segments.length, 1);
  const span = 360 / n;
  const doneCount = segments.filter((s) => s.state === "done").length;

  const liveText =
    outcome.kind === "done" ? t("update.focus.doneSr", { version: target }) : outcome.kind === "running" ? currentLabel : "";
  const live = (
    <>
      <div className={styles.sr} role="status" aria-live="polite">
        {liveText}
      </div>
      <div className={styles.sr} role="alert">
        {outcome.kind === "failed" ? outcome.message : ""}
      </div>
    </>
  );

  if (minimized) {
    return createPortal(
      <>
        {live}
        <button
        ref={pillRef}
        type="button"
        className={styles.pill}
        onClick={() => setMinimized(false)}
        aria-label={`${pillText}. ${t("update.focus.open")}`}
      >
        <svg viewBox="0 0 36 36" aria-hidden="true">
          <circle cx="18" cy="18" r="14" className={styles.pillTrack} />
          <circle
            cx="18"
            cy="18"
            r="14"
            className={styles.pillFill}
            pathLength={100}
            strokeDasharray={`${Math.round(((doneCount + 0.5) / n) * 100)} 100`}
          />
        </svg>
        <span>{pillText}</span>
        <b>{formatDuration(totalMs)}</b>
      </button>
      </>,
      document.body,
    );
  }

  return createPortal(
    <>
    {live}
    <div className={styles.overlay}>
      <div className={styles.veil} aria-hidden="true" />
      <div ref={stageRef} className={styles.stage} role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <div className={styles.dial} data-outcome={outcome.kind} data-scope={scope}>
          <svg viewBox="-110 -50 720 600" aria-hidden="true">
            <g transform="rotate(-90 250 250)">
              {segments.map((segment, i) => (
                <circle
                  key={`bg-${segment.key}`}
                  className={styles.segBg}
                  cx="250"
                  cy="250"
                  r={R}
                  pathLength={360}
                  strokeDasharray={`${span - GAP} ${360 - span + GAP}`}
                  strokeDashoffset={-(i * span + GAP / 2)}
                />
              ))}
              {segments.map((segment, i) =>
                segment.state === "todo" ? null : (
                  <circle
                    key={`fg-${segment.key}`}
                    className={styles.seg}
                    data-state={segment.state}
                    cx="250"
                    cy="250"
                    r={R}
                    pathLength={360}
                    strokeDasharray={
                      segment.state === "now"
                        ? `${(span - GAP) * 0.6} ${360 - (span - GAP) * 0.6}`
                        : `${span - GAP} ${360 - span + GAP}`
                    }
                    strokeDashoffset={-(i * span + GAP / 2)}
                  />
                ),
              )}
            </g>
            {segments.map((segment, i) => {
              const angle = ((i + 0.5) * span * Math.PI) / 180;
              const x = 250 + (R + 42) * Math.sin(angle);
              const y = 250 - (R + 42) * Math.cos(angle) + 6;
              const anchor = Math.abs(x - 250) < 30 ? "middle" : x > 250 ? "start" : "end";
              return (
                <text
                  key={`tx-${segment.key}`}
                  className={styles.tick}
                  data-state={segment.state}
                  x={x}
                  y={y}
                  textAnchor={anchor}
                >
                  {segment.detail ? `${segment.label} ${segment.detail}` : segment.label}
                </text>
              );
            })}
          </svg>
          <div className={styles.center}>
            {outcome.kind === "done" ? (
              <>
                <span className={styles.kicker}>{t("update.focus.doneKicker")}</span>
                <span className={styles.count} aria-hidden="true">
                  {outcome.reloadInSecs}
                </span>
                <span className={styles.label}>{t("update.focus.reloadIn")}</span>
              </>
            ) : (
              <>
                <span className={styles.kicker}>{kicker}</span>
                <span className={styles.count}>
                  {current}
                  <small>/{n}</small>
                </span>
                <span className={styles.label}>{currentLabel}</span>
                {running && stepStartedMs !== undefined ? (
                  <span className={styles.meta}>
                    {t("update.focus.since", { time: formatDuration(now - stepStartedMs) })}
                    {hint ? ` · ${hint}` : ""}
                  </span>
                ) : null}
              </>
            )}
            <span className={styles.total}>{t("update.focus.total", { time: formatDuration(totalMs) })}</span>
          </div>
        </div>

        <div className={styles.panel}>
          <div className={styles.eyebrow}>
            {t(
              outcome.kind === "done"
                ? "update.focus.eyebrowDone"
                : outcome.kind === "failed"
                  ? "update.focus.eyebrowFailed"
                  : scope === "cluster"
                    ? "update.focus.eyebrowCluster"
                    : "update.focus.eyebrow",
            )}
            {badge ? ` · ${badge}` : ""}
          </div>
          {outcome.kind === "done" ? (
            <h2 id={titleId} className={styles.title}>
              {t("update.focus.doneLead")} <em>{target}</em>
              {joinTail(t("update.focus.doneTail"))}
            </h2>
          ) : outcome.kind === "failed" ? (
            <h2 id={titleId} className={styles.title}>
              {t("update.focus.failedTitle")}
            </h2>
          ) : (
            <h2 id={titleId} className={styles.title}>
              {t("update.focus.titleLead")} <em>{target}</em>
              {joinTail(t("update.focus.titleTail"))}
            </h2>
          )}
          <p className={styles.lede}>
            {outcome.kind === "done"
              ? t("update.focus.doneBody", { time: formatDuration(totalMs), n: outcome.reloadInSecs })
              : outcome.kind === "failed"
                ? outcome.message
                : `${currentLabel}. ${t("update.focus.lede")}`}
          </p>

          {children}

          {running ? <p className={styles.note}>{note}</p> : null}

          <div className={styles.actions}>
            {outcome.kind === "running" ? (
              <button ref={actionRef} type="button" className={styles.btn} onClick={() => setMinimized(true)}>
                {t("update.focus.minimize")}
              </button>
            ) : outcome.kind === "done" ? (
              <button ref={actionRef} type="button" className={styles.btnPrimary} onClick={onReloadNow}>
                {t("update.focus.reloadNow")}
              </button>
            ) : (
              <button ref={actionRef} type="button" className={styles.btn} onClick={onClose}>
                {t("update.focus.close")}
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
    </>,
    document.body,
  );
}

/** Small glass box with heading and right-aligned summary. */
export function FocusBox({ title, summary, children }: { title: string; summary?: string; children: ReactNode }) {
  return (
    <div className={styles.box}>
      <div className={styles.boxHead}>
        <span>{title}</span>
        {summary ? <b>{summary}</b> : null}
      </div>
      {children}
    </div>
  );
}

/** Step strip: one bar per step with label and duration. */
export function FocusSteps({ steps }: { steps: FocusSegment[] }) {
  return (
    <ol className={styles.steps}>
      {steps.map((step) => (
        <li key={step.key} data-state={step.state}>
          <span>{step.label}</span>
          {step.detail ? <small>{step.detail}</small> : null}
        </li>
      ))}
    </ol>
  );
}

/** Cluster node rows. */
export function FocusNodes({
  nodes,
}: {
  nodes: { key: string; name: string; sub?: string; state: SegmentState; status: string }[];
}) {
  return (
    <ul className={styles.nodes}>
      {nodes.map((node) => (
        <li key={node.key} data-state={node.state}>
          <i aria-hidden="true" />
          <span className={styles.nodeName}>
            {node.name}
            {node.sub ? <small> · {node.sub}</small> : null}
          </span>
          <span className={styles.nodeStatus}>{node.status}</span>
        </li>
      ))}
    </ul>
  );
}
