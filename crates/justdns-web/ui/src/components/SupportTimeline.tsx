// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useState } from "react";

import { api, type JournalEvent } from "../lib/api";
import { copyText } from "../lib/home";
import { useI18n } from "../lib/i18n";
import styles from "./SupportCard.module.css";

const LIMIT = 300;
const REFRESH_MS = 30_000;

interface Props {
  /** Area filter, "" = all. */
  area: string;
  areaLabel: (area: string) => string;
  lineOf: (e: JournalEvent) => string;
  timeFmt: Intl.DateTimeFormat;
}

/** Journal of the last 24 h, newest first, every row copyable. */
export function SupportTimeline({ area, areaLabel, lineOf, timeFmt }: Props) {
  const { t } = useI18n();
  const [events, setEvents] = useState<JournalEvent[] | null>(null);
  const [problemsOnly, setProblemsOnly] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    setEvents(null);
    setError(null);
    const load = () => {
      if (document.hidden) return;
      api
        .supportJournal(area, 24, LIMIT, controller.signal)
        .then((next) => {
          if (!active) return;
          setEvents(next);
          setError(null);
        })
        .catch((err: unknown) => {
          if (!active || controller.signal.aborted) return;
          setError(err instanceof Error ? err.message : String(err));
        });
    };
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      active = false;
      controller.abort();
      window.clearInterval(timer);
    };
  }, [area]);

  async function copy(id: string, text: string) {
    if (await copyText(text)) {
      setCopied(id);
      window.setTimeout(() => setCopied((c) => (c === id ? null : c)), 1500);
    }
  }

  const shown = (events ?? []).filter(
    (e) => !problemsOnly || e.outcome === "warn" || e.outcome === "fail",
  );

  return (
    <div className={styles.block}>
      <div className={styles.timelineHead}>
        <h3 className={styles.sub}>
          {area
            ? t("support.timelineTitleArea", { area: areaLabel(area) })
            : t("support.timelineTitle")}
        </h3>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={problemsOnly}
            onChange={(e) => setProblemsOnly(e.target.checked)}
          />
          {t("support.timelineProblemsOnly")}
        </label>
        {shown.length > 0 && (
          <button
            type="button"
            className={styles.copy}
            onClick={() => copy("all", shown.map(lineOf).join("\n"))}
          >
            {copied === "all" ? t("support.copied") : t("support.copyAll")}
          </button>
        )}
      </div>
      {error && !events ? (
        <p className={styles.note} data-tone="error">
          {t("support.problemsError", { error })}
        </p>
      ) : !events ? (
        <p className={styles.none}>{t("support.problemsLoading")}</p>
      ) : shown.length === 0 ? (
        <p className={styles.none}>{t("support.timelineEmpty")}</p>
      ) : (
        <ol className={styles.timeline}>
          {shown.map((e, index) => {
            const id = `${e.area}-${e.action}-${e.key ?? ""}-${e.atMs}-${index}`;
            return (
              <li
                key={id}
                className={styles.tRow}
                data-outcome={e.outcome}
                data-all={!area || undefined}
              >
                <span className={styles.pTime}>{timeFmt.format(new Date(e.lastMs ?? e.atMs))}</span>
                {!area && <span className={styles.tArea}>{areaLabel(e.area)}</span>}
                <span className={styles.tDetail}>
                  {e.detail ?? e.action}
                  {e.count && e.count > 1 ? ` (${t("support.times", { count: e.count })})` : ""}
                </span>
                <button
                  type="button"
                  className={styles.copySmall}
                  onClick={() => copy(id, lineOf(e))}
                  aria-label={`${t("support.copy")}: ${timeFmt.format(new Date(e.lastMs ?? e.atMs))} ${areaLabel(e.area)}`}
                >
                  {copied === id ? t("support.copied") : t("support.copy")}
                </button>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}
