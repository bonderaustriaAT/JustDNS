import { useEffect, useMemo, useState } from "react";

import {
  api,
  type ClockSlot,
  type RangeStats,
  type ReasonCountEntry,
  type TypeCountEntry,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Stats.module.css";

const TYPE_NAMES: Record<number, string> = {
  1: "A",
  2: "NS",
  5: "CNAME",
  6: "SOA",
  12: "PTR",
  15: "MX",
  16: "TXT",
  28: "AAAA",
  33: "SRV",
  43: "DS",
  48: "DNSKEY",
  65: "HTTPS",
  257: "CAA",
};

const REASON_KEYS: Record<string, MessageKey> = {
  blocklist: "stats.reasonBlocklist",
  phishing: "stats.reasonPhishing",
  threat_ip: "stats.reasonThreatIp",
  warning: "stats.reasonWarning",
};

function typeName(code: number): string {
  return TYPE_NAMES[code] ?? `TYPE${code}`;
}

export function Stats() {
  const { t, locale } = useI18n();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);

  const [range, setRange] = useState<RangeStats | null>(null);
  const [types, setTypes] = useState<TypeCountEntry[]>([]);
  const [reasons, setReasons] = useState<ReasonCountEntry[]>([]);
  const [clock, setClock] = useState<ClockSlot[]>([]);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    const ctrl = new AbortController();
    const now = Date.now();
    const from = now - 86_400_000;

    setLoading(true);
    Promise.all([
      api.statsRange(from, now, "all", ctrl.signal),
      api.queryTypes(from, now, "all", ctrl.signal),
      api.blockReasons(from, now, "all", ctrl.signal),
      api.statsClock("all", ctrl.signal),
    ])
      .then(([r, qt, br, c]) => {
        setRange(r);
        setTypes(qt);
        setReasons(br);
        setClock(c.slots);
        setLoading(false);
      })
      .catch(() => setLoading(false));

    return () => ctrl.abort();
  }, []);

  if (loading && !range)
    return <div className={styles.empty}>{t("stats.last24h")}...</div>;

  const total = range?.total ?? 0;
  const blocked = range?.blocked ?? 0;
  const cached = range?.cached ?? 0;
  const blockPct = total > 0 ? ((blocked / total) * 100).toFixed(1) : "0";
  const cachePct = total > 0 ? ((cached / total) * 100).toFixed(1) : "0";
  const maxType = types.length > 0 ? types[0].count : 1;
  const maxReason = reasons.length > 0 ? reasons[0].count : 1;
  const clockMax = Math.max(1, ...clock.map((s) => s.total));

  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <h1 className={styles.title}>{t("stats.title")}</h1>
        <p className={styles.lead}>{t("stats.lead")}</p>
      </div>

      <div className={styles.kpis}>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiTotal")}</span>
          <span className={styles.kpiValue}>{nf.format(total)}</span>
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiBlocked")}</span>
          <span className={styles.kpiValue}>{nf.format(blocked)}</span>
          <span className={styles.kpiSub}>{blockPct} %</span>
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiCached")}</span>
          <span className={styles.kpiValue}>{nf.format(cached)}</span>
          <span className={styles.kpiSub}>{cachePct} %</span>
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiClients")}</span>
          <span className={styles.kpiValue}>{nf.format(range?.activeClients ?? 0)}</span>
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiMedian")}</span>
          <span className={styles.kpiValue}>
            {range?.medianMs != null ? `${range.medianMs.toFixed(1)} ms` : "—"}
          </span>
        </div>
      </div>

      <div className={styles.clock}>
        <span className={styles.sectionTitle}>{t("stats.timeline")}</span>
        <div className={styles.clockBars}>
          {clock.map((slot) => (
            <div
              key={slot.slotMs}
              className={styles.clockBar}
              style={{ blockSize: `${(slot.total / clockMax) * 100}%` }}
              title={`${nf.format(slot.total)} (${nf.format(slot.blocked)} ${t("stats.kpiBlocked").toLowerCase()})`}
            />
          ))}
        </div>
      </div>

      <div className={styles.grid}>
        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.queryTypes")}</span>
          <div className={styles.bars}>
            {types.slice(0, 8).map((entry) => (
              <div key={entry.type} className={styles.barRow}>
                <span className={styles.barLabel}>{typeName(entry.type)}</span>
                <div className={styles.barTrack}>
                  <div
                    className={styles.barFill}
                    style={{ inlineSize: `${(entry.count / maxType) * 100}%` }}
                  />
                </div>
                <span className={styles.barCount}>{nf.format(entry.count)}</span>
              </div>
            ))}
            {types.length === 0 && (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>
        </div>

        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.blockReasons")}</span>
          <div className={styles.bars}>
            {reasons.map((entry) => (
              <div key={entry.reason} className={styles.barRow}>
                <span className={styles.barLabel}>
                  {REASON_KEYS[entry.reason] ? t(REASON_KEYS[entry.reason]) : entry.reason}
                </span>
                <div className={styles.barTrack}>
                  <div
                    className={styles.barFill}
                    data-kind="blocked"
                    style={{ inlineSize: `${(entry.count / maxReason) * 100}%` }}
                  />
                </div>
                <span className={styles.barCount}>{nf.format(entry.count)}</span>
              </div>
            ))}
            {reasons.length === 0 && (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>
        </div>

        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.topBlocked")}</span>
          <div className={styles.list}>
            {(range?.topBlocked ?? []).map((entry) => (
              <div key={entry.name} className={styles.listRow}>
                <span className={styles.listName}>{entry.name}</span>
                <span className={styles.listCount}>{nf.format(entry.count)}</span>
              </div>
            ))}
            {(range?.topBlocked ?? []).length === 0 && (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>
        </div>

        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.topClients")}</span>
          <div className={styles.list}>
            {(range?.topClients ?? []).map((entry) => (
              <div key={entry.client} className={styles.listRow}>
                <span className={styles.listName}>{entry.name ?? entry.client}</span>
                <span className={styles.listCount}>{nf.format(entry.count)}</span>
              </div>
            ))}
            {(range?.topClients ?? []).length === 0 && (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
