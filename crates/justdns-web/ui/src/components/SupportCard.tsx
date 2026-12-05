// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useState } from "react";

import { api, type JournalEvent, type SupportStatus } from "../lib/api";
import { copyText } from "../lib/home";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { saveBlob } from "../lib/saveBlob";
import styles from "./SupportCard.module.css";
import { SupportReproduce } from "./SupportReproduce";
import { SupportTimeline } from "./SupportTimeline";

const HOURS = [1, 6, 12, 24] as const;
const REFRESH_MS = 30_000;

/** Rough IPv4/IPv6 check; the server validates exactly. */
function looksLikeIp(value: string): boolean {
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(value);
  if (v4) return v4.slice(1).every((part) => Number(part) <= 255);
  return value.includes(":") && /^[0-9a-fA-F:.]+$/.test(value);
}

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
  const [device, setDevice] = useState("");
  const [cluster, setCluster] = useState(false);
  const [area, setArea] = useState("");
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload((n) => n + 1), []);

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
  }, [reload]);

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

  const clusterAvailable = Boolean(status?.ha?.enabled && (status.ha.peers ?? 0) > 0);

  async function create() {
    const ip = device.trim();
    if (ip && !looksLikeIp(ip)) {
      setMessage({ tone: "error", text: t("support.deviceInvalid") });
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      const bundle = await api.supportBundle(hours, anonymize, {
        device: ip,
        cluster: cluster && clusterAvailable,
      });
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

      <div className={styles.controls}>
        <label className={styles.field}>
          <span className={styles.label}>{t("support.device")}</span>
          <input
            className={styles.input}
            value={device}
            onChange={(e) => setDevice(e.target.value)}
            placeholder={t("support.devicePlaceholder")}
            inputMode="text"
            spellCheck={false}
            disabled={busy}
            aria-describedby="support-device-hint"
          />
        </label>
        {clusterAvailable && status?.ha && (
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={cluster}
              onChange={(e) => setCluster(e.target.checked)}
              disabled={busy}
            />
            {t("support.cluster", { count: status.ha.peers })}
          </label>
        )}
      </div>
      <p id="support-device-hint" className={styles.hint}>
        {t("support.deviceHint")}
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
            <li>
              <button
                type="button"
                className={styles.area}
                aria-pressed={area === ""}
                onClick={() => setArea("")}
              >
                <span className={styles.areaName}>{t("support.areaAll")}</span>
              </button>
            </li>
            {areas.map((a) => (
              <li key={a.area}>
                <button
                  type="button"
                  className={styles.area}
                  data-problem={a.problems > 0 || undefined}
                  aria-pressed={area === a.area}
                  onClick={() => setArea((cur) => (cur === a.area ? "" : a.area))}
                >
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
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}

      <SupportTimeline area={area} areaLabel={areaLabel} lineOf={lineOf} timeFmt={timeFmt} />

      <SupportReproduce onEnded={refresh} />
    </section>
  );
}
