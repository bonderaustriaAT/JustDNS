// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef, useState } from "react";

import { api, type ReproduceView } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./SupportCard.module.css";

const MINUTES = [2, 5, 10, 15, 30] as const;
const POLL_MS = 5_000;

function clock(seconds: number): string {
  const s = Math.max(0, seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** "Fehler nachstellen": debug log level for a few minutes, server side. */
export function SupportReproduce({ onEnded }: { onEnded?: () => void }) {
  const { t } = useI18n();
  const [minutes, setMinutes] = useState<number>(5);
  const [view, setView] = useState<ReproduceView | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    const load = () => {
      if (document.hidden) return;
      api
        .reproduce(controller.signal)
        .then((next) => {
          setView(next);
          setNow(Date.now());
          setError(null);
        })
        .catch(() => {});
    };
    load();
    const timer = window.setInterval(load, POLL_MS);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, []);

  // Window ended (expired or stopped): refresh the card.
  const wasActive = useRef(false);
  useEffect(() => {
    const active = view?.active ?? false;
    if (wasActive.current && !active) onEnded?.();
    wasActive.current = active;
  }, [view?.active, onEnded]);

  useEffect(() => {
    if (!view?.active) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [view?.active]);

  async function run(action: () => Promise<ReproduceView>) {
    setBusy(true);
    setError(null);
    try {
      setView(await action());
      setNow(Date.now());
    } catch (err) {
      setError(err instanceof Error ? err.message : t("common.unknownError"));
    } finally {
      setBusy(false);
    }
  }

  const remaining =
    view?.active && view.untilMs ? Math.ceil((view.untilMs - now) / 1000) : 0;

  return (
    <div className={styles.block}>
      <h3 className={styles.sub}>{t("support.reproTitle")}</h3>
      <p className={styles.text}>{t("support.reproText")}</p>
      {view?.active ? (
        <div className={styles.controls}>
          <p className={styles.countdown} role="timer" aria-live="off">
            {t("support.reproRunning", { time: clock(remaining) })}
          </p>
          <button
            type="button"
            className={styles.copy}
            onClick={() => run(api.stopReproduce)}
            disabled={busy}
          >
            {t("support.reproStop")}
          </button>
        </div>
      ) : (
        <div className={styles.controls}>
          <label className={styles.field}>
            <span className={styles.label}>{t("support.reproMinutes")}</span>
            <select
              className={styles.select}
              value={minutes}
              onChange={(e) => setMinutes(Number(e.target.value))}
              disabled={busy}
            >
              {MINUTES.map((m) => (
                <option key={m} value={m}>
                  {t("support.reproMinutesOption", { minutes: m })}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            className={styles.primary}
            onClick={() => run(() => api.startReproduce(minutes))}
            disabled={busy}
          >
            {t("support.reproStart")}
          </button>
        </div>
      )}
      {error && (
        <p className={styles.note} data-tone="error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
