// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";

import { api, type RestartJob } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { RESTART_CHECK_EVENT } from "../lib/restartSignal";
import { useAuth } from "../state/auth";
import styles from "./RestartBanner.module.css";

/** Takt, in dem ohne Anlass nachgesehen wird. */
const POLL_MS = 30_000;
/** Takt, in dem auf die Rückkehr des Knotens gewartet wird. */
const BACK_POLL_MS = 2_000;
/** So lange wird auf die Rückkehr gewartet, bevor die Seite es selbst versucht. */
const BACK_TIMEOUT_MS = 120_000;
const DISMISS_KEY = "justdns.restartDismissed";

/** Der Hinweis, der direkt nach dem Umlegen einer Einstellung oben erscheint,
 *  wenn sie erst nach einem Neustart greift: ein Klick startet den Knoten neu,
 *  „Später" legt ihn bis zum nächsten Besuch weg. Nur für Administratoren —
 *  nur sie dürfen neu starten. */
export function RestartBanner() {
  const { t } = useI18n();
  const { isAdmin } = useAuth();
  const [pending, setPending] = useState<string[]>([]);
  const [job, setJob] = useState<RestartJob | null>(null);
  const [busy, setBusy] = useState(false);
  const dismissed = useRef<string>("");

  const look = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const info = await api.getRestart(signal);
        setPending(info.pending);
        setJob(info.job ?? null);
      } catch {
        /* Kein Hinweis, wenn die Abfrage nicht geht. */
      }
    },
    [],
  );

  useEffect(() => {
    if (!isAdmin) return;
    try {
      dismissed.current = sessionStorage.getItem(DISMISS_KEY) ?? "";
    } catch {
      dismissed.current = "";
    }
    const controller = new AbortController();
    void look(controller.signal);
    const onAsk = () => void look();
    window.addEventListener(RESTART_CHECK_EVENT, onAsk);
    const timer = window.setInterval(onAsk, POLL_MS);
    return () => {
      controller.abort();
      window.removeEventListener(RESTART_CHECK_EVENT, onAsk);
      window.clearInterval(timer);
    };
  }, [isAdmin, look]);

  // Während des Neustarts wird gewartet, bis der Knoten wieder antwortet, und
  // die Seite dann neu geladen — sonst steht die Oberfläche auf altem Stand.
  useEffect(() => {
    if (!busy) return;
    const until = Date.now() + BACK_TIMEOUT_MS;
    const timer = window.setInterval(() => {
      if (Date.now() > until) {
        window.clearInterval(timer);
        window.location.reload();
        return;
      }
      void api
        .getRestart()
        .then(() => {
          window.clearInterval(timer);
          window.location.reload();
        })
        .catch(() => {
          /* Noch unten, weiter warten. */
        });
    }, BACK_POLL_MS);
    return () => window.clearInterval(timer);
  }, [busy]);

  if (!isAdmin) return null;
  // Läuft ein Neustart über mehrere Knoten, zeigt die Pille, wie weit er ist.
  if (job?.running) {
    const done = job.nodes.filter((node) => node.phase === "done").length;
    const at = job.nodes.find((node) => node.phase === "restarting");
    return (
      <div className={styles.banner} data-tone="running" role="status">
        <svg className={styles.spin} viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="12" r="9" />
          <path d="M12 3a9 9 0 0 1 9 9" />
        </svg>
        <span className={styles.title}>
          {t("restart.jobRunning", { done, all: job.nodes.length })}
          {at && <span className={styles.what}> · {at.label}</span>}
        </span>
      </div>
    );
  }
  if (busy) {
    return (
      <div className={styles.banner} data-tone="running" role="status">
        <svg className={styles.spin} viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="12" r="9" />
          <path d="M12 3a9 9 0 0 1 9 9" />
        </svg>
        <span className={styles.title}>
          {t("restart.running")} <span className={styles.what}>· {t("restart.runningSub")}</span>
        </span>
      </div>
    );
  }

  const key = pending.join(",");
  if (pending.length === 0 || key === dismissed.current) return null;

  const names = pending.map((id) => t(`restart.pending.${id}` as MessageKey));
  const title =
    pending.length === 1
      ? t("restart.bannerOne", { name: names[0] })
      : t("restart.bannerMany", { count: pending.length });

  function later() {
    try {
      sessionStorage.setItem(DISMISS_KEY, key);
    } catch {
      /* Ohne Speicher kommt der Hinweis beim nächsten Takt wieder. */
    }
    dismissed.current = key;
    setPending([]);
  }

  async function now() {
    setBusy(true);
    try {
      await api.restart();
    } catch {
      setBusy(false);
    }
  }

  return (
    <div className={styles.banner} role="status">
      <svg className={styles.sig} viewBox="0 0 12 12" aria-hidden="true">
        <circle cx="6" cy="6" r="5" />
        <circle className={styles.core} cx="6" cy="6" r="2" />
      </svg>
      <span className={styles.title}>
        {title}
        {pending.length > 1 && <span className={styles.what}> · {names.join(", ")}</span>}
      </span>
      <div className={styles.actions}>
        <button type="button" className={styles.go} onClick={() => void now()}>
          {t("restart.now")}
        </button>
        <button type="button" className={styles.later} onClick={later}>
          {t("restart.later")}
        </button>
      </div>
    </div>
  );
}
