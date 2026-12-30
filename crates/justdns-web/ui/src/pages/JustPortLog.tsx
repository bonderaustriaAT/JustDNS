import { useCallback, useEffect, useState } from "react";

import { api, type AccessLogEntry } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./JustPortLog.module.css";

const POLL_MS = 5_000;
const LIMIT = 200;

function statusColor(s: number): string {
  if (s >= 500) return "var(--red)";
  if (s >= 400) return "var(--amber)";
  if (s >= 300) return "var(--blue)";
  return "var(--green)";
}

function fmtTime(ts: number): string {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function JustPortLog() {
  const { t } = useI18n();
  const [entries, setEntries] = useState<AccessLogEntry[]>([]);
  const [hostFilter, setHostFilter] = useState("");
  const [loading, setLoading] = useState(true);

  const load = useCallback(
    (signal?: AbortSignal) =>
      api
        .justPortAccessLog(LIMIT, hostFilter || undefined, signal)
        .then(setEntries)
        .catch(() => {})
        .finally(() => setLoading(false)),
    [hostFilter],
  );

  useEffect(() => {
    const ac = new AbortController();
    load(ac.signal);
    const id = setInterval(() => load(ac.signal), POLL_MS);
    return () => {
      ac.abort();
      clearInterval(id);
    };
  }, [load]);

  const hosts = [...new Set(entries.map((e) => e.host))].sort();

  return (
    <div className={styles.page}>
      <header className={styles.hero}>
        <h1>{t("port.log.title")}</h1>
        <p>{t("port.log.desc")}</p>
      </header>

      <div className={styles.toolbar}>
        {hosts.length > 1 && (
          <select
            value={hostFilter}
            onChange={(e) => setHostFilter(e.target.value)}
            className={styles.filterSelect}
            aria-label="Host filter"
          >
            <option value="">{t("port.log.allHosts")}</option>
            {hosts.map((h) => (
              <option key={h} value={h}>
                {h}
              </option>
            ))}
          </select>
        )}
        <span className={styles.count}>
          {t("port.log.count", { n: entries.length })}
        </span>
      </div>

      <div className={styles.logWrap} aria-busy={loading}>
        <table className={styles.logTable}>
          <thead>
            <tr>
              <th>{t("port.log.time")}</th>
              <th>{t("port.log.client")}</th>
              <th>{t("port.log.host")}</th>
              <th>{t("port.log.method")}</th>
              <th>{t("port.log.path")}</th>
              <th>{t("port.log.status")}</th>
              <th>{t("port.log.latency")}</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((e, i) => (
              <tr key={i}>
                <td className={styles.mono}>{fmtTime(e.timestamp)}</td>
                <td className={styles.mono}>{e.client}</td>
                <td>{e.host}</td>
                <td className={styles.mono}>{e.method}</td>
                <td className={styles.path} title={e.path}>
                  {e.path}
                </td>
                <td>
                  <span className={styles.status} style={{ color: statusColor(e.status) }}>
                    {e.status}
                  </span>
                </td>
                <td className={styles.mono}>{e.latency_ms} ms</td>
              </tr>
            ))}
            {!loading && entries.length === 0 && (
              <tr>
                <td colSpan={7} className={styles.empty}>
                  {t("port.log.empty")}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
