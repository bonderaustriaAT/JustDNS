// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useState } from "react";

import { api, type JournalEvent, type SupportStatus } from "../lib/api";
import { copyText } from "../lib/home";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { saveBlob } from "../lib/saveBlob";
import styles from "./SupportCard.module.css";

const HOURS = [1, 6, 12, 24] as const;
const REFRESH_MS = 30_000;

/** Support bundle button and current problems from the journal. */
export function SupportCard() {
  const { t, locale } = useI18n();
  const [hours, setHours] = useState<number>(1);
  const [anonymize, setAnonymize] = useState(true);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: "ok" | "error"; text: string } | null>(null);
  const [status, setStatus] = useState<SupportStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    const load = () => {
      if (document.hidden) return;
      api
        .supportStatus(controller.signal)
        .then((next) => {
          if (!active) return;
          setStatus(next);
          setLoadError(null);
        })
        .catch((err: unknown) => {
          if (!active || controller.signal.aborted) return;
          setLoadError(err instanceof Error ? err.message : String(err));
        });
    };
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      active = false;
      controller.abort();
      window.clearInterval(timer);
    };
  }, []);

  const timeFmt = new Intl.DateTimeFormat(locale, {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });

  const areaLabel = (area: string) => {
    const key = `support.area.${area}` as MessageKey;
    const text = t(key);
    return text === key ? area : text;
  };

  const lineOf = (e: JournalEvent) => {
    const at = timeFmt.format(new Date(e.lastMs ?? e.atMs));
    const times = e.count && e.count > 1 ? ` (${e.count}x)` : "";
    const key = e.key ? ` ${e.key}` : "";
    return `${at} [${e.area}] ${e.action}${key} ${e.outcome}${times}: ${e.detail ?? ""}`.trim();
  };

  async function create() {
    setBusy(true);
    setMessage(null);
    try {
      const bundle = await api.supportBundle(hours, anonymize);
      saveBlob(bundle.blob, bundle.fileName);
      setMessage({ tone: "ok", text: t("support.done", { file: bundle.fileName }) });
    } catch (err) {
      const error = err instanceof Error ? err.message : t("common.unknownError");
      setMessage({ tone: "error", text: t("support.failed", { error }) });
    } finally {
      setBusy(false);
    }
  }

  async function copy(id: string, text: string) {
    if (await copyText(text)) {
      setCopied(id);
      window.setTimeout(() => setCopied((c) => (c === id ? null : c)), 1500);
    }
  }

  const problems = status?.problems ?? [];
  const areas = status?.areas ?? [];

  return (
    <section className={styles.card} aria-labelledby="support-title">
      <div className={styles.top}>
        <div className={styles.lead}>
          <h2 id="support-title" className={styles.title}>
            {t("support.title")}
          </h2>
          <p className={styles.text}>{t("support.text")}</p>
        </div>
        <div className={styles.controls}>
          <label className={styles.field}>
            <span className={styles.label}>{t("support.hours")}</span>
            <select
              className={styles.select}
              value={hours}
              onChange={(e) => setHours(Number(e.target.value))}
              disabled={busy}
            >
              {HOURS.map((h) => (
                <option key={h} value={h}>
                  {t("support.hoursOption", { hours: h })}
                </option>
              ))}
            </select>
          </label>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={anonymize}
              onChange={(e) => setAnonymize(e.target.checked)}
              disabled={busy}
              aria-describedby="support-anon-hint"
            />
            {t("support.anonymize")}
          </label>
          <button type="button" className={styles.primary} onClick={create} disabled={busy}>
            {busy ? t("support.creating") : t("support.create")}
          </button>
        </div>
      </div>

      <p id="support-anon-hint" className={styles.hint}>
        {t("support.anonymizeHint")}
      </p>

      <div role="status" aria-live="polite">
        {message?.tone === "ok" && (
          <p className={styles.note} data-tone="ok">
            {message.text}
          </p>
        )}
      </div>
      {message?.tone === "error" && (
        <p className={styles.note} data-tone="error" role="alert">
          {message.text}
        </p>
      )}

      {status && !status.fileLog && <p className={styles.note}>{t("support.problemsFileLogOff")}</p>}

      <div>
        <h3 className={styles.sub}>{t("support.problemsTitle")}</h3>
        {loadError && !status ? (
          <p className={styles.note} data-tone="error">
            {t("support.problemsError", { error: loadError })}
          </p>
        ) : !status ? (
          <p className={styles.none}>{t("support.problemsLoading")}</p>
        ) : problems.length === 0 ? (
          <p className={styles.none}>{t("support.problemsNone")}</p>
        ) : (
          <ul className={styles.problems}>
            {problems.map((p, index) => {
              const id = `${p.area}-${p.action}-${p.key ?? ""}-${p.atMs}-${index}`;
              return (
                <li key={id} className={styles.problem} data-outcome={p.outcome}>
                  <div className={styles.pMain}>
                    <span className={styles.pArea}>{areaLabel(p.area)}</span>
                    {p.key && <span className={styles.pKey}>{p.key}</span>}
                    <span className={styles.pTime}>
                      {timeFmt.format(new Date(p.lastMs ?? p.atMs))}
                      {p.count && p.count > 1 ? ` · ${t("support.times", { count: p.count })}` : ""}
                    </span>
                    <p className={styles.pDetail}>{p.detail ?? p.action}</p>
                  </div>
                  <button type="button" className={styles.copy} onClick={() => copy(id, lineOf(p))}>
                    {copied === id ? t("support.copied") : t("support.copy")}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>

      {areas.length > 0 && (
        <div>
          <h3 className={styles.sub}>{t("support.areasTitle")}</h3>
          <ul className={styles.areas}>
            {areas.map((a) => (
              <li key={a.area} className={styles.area} data-problem={a.problems > 0 || undefined}>
                <span className={styles.areaName}>{areaLabel(a.area)}</span>
                <span className={styles.areaCount}>
                  {a.problems > 0
                    ? a.problems === 1
                      ? t("support.areaProblemsOne")
                      : t("support.areaProblems", { count: a.problems })
                    : a.events === 1
                      ? t("support.areaEventsOne")
                      : t("support.areaEvents", { count: a.events })}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
