import { useEffect, useMemo, useState } from "react";

import { api, type ClusterNodeStats, type ClusterStats as ClusterStatsData } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./ClusterStats.module.css";

const WINDOWS = [1, 6, 24] as const;
type WindowHours = (typeof WINDOWS)[number];
const REFRESH_MS = 30_000;
const HOUR_MS = 3_600_000;

/** Up to four nodes, each with its own tone. */
const TONES = ["var(--signal-strong)", "var(--s-cache)", "var(--s-rw)", "var(--violet)"];

function Spark({ node, max }: { node: ClusterNodeStats; max: number }) {
  return (
    <svg
      className={styles.spark}
      viewBox={`0 0 ${Math.max(1, node.hourly.length * 4 - 1)} 28`}
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      {node.hourly.map((h, i) => {
        const total = max ? (h.total / max) * 26 : 0;
        const blocked = max ? (h.blocked / max) * 26 : 0;
        const x = i * 4;
        return (
          <g key={h.hourMs}>
            {total > 0 && <rect className={styles.sparkOk} x={x} y={28 - total} width={3} height={total} rx={1} />}
            {blocked > 0 && <rect className={styles.sparkBlock} x={x} y={28 - blocked} width={3} height={blocked} rx={1} />}
            {total === 0 && <rect className={styles.sparkNil} x={x} y={26.5} width={3} height={1.5} rx={0.75} />}
          </g>
        );
      })}
    </svg>
  );
}

/** Per-node load of the cluster: who answered how much, blocked, cached. */
export function ClusterStats() {
  const { t, locale } = useI18n();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const nf1 = useMemo(
    () => new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    [locale],
  );
  const [hours, setHours] = useState<WindowHours>(24);
  const [data, setData] = useState<ClusterStatsData | null>(null);
  const [day, setDay] = useState<ClusterStatsData | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    let timer = 0;
    const load = async () => {
      const to = Date.now();
      try {
        const [win, full] = await Promise.all([
          api.clusterStats(to - hours * HOUR_MS, to, controller.signal),
          hours === 24 ? null : api.clusterStats(to - 24 * HOUR_MS, to, controller.signal),
        ]);
        setData(win);
        setDay(full ?? win);
        setFailed(false);
      } catch {
        if (!controller.signal.aborted) setFailed(true);
      }
      if (controller.signal.aborted) return;
      timer = window.setTimeout(load, REFRESH_MS);
    };
    void load();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [hours]);

  if (failed && !data) return <p className={styles.note}>{t("cluster.statsFailed")}</p>;
  if (!data) return <div className={styles.skeleton} aria-hidden="true" />;

  const nodes = data.nodes;
  const sparkMax = Math.max(1, ...(day?.nodes ?? []).flatMap((n) => n.hourly.map((h) => h.total)));
  const sparkOf = (id: string) => day?.nodes.find((n) => n.nodeId === id);
  const pct = (part: number, whole: number) => (whole ? Math.round((part / whole) * 100) : 0);
  const ago = (ms: number | null) => {
    if (ms == null) return t("cluster.never");
    const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
    if (s < 60) return t("cluster.secondsAgo", { n: s });
    const m = Math.round(s / 60);
    if (m < 60) return t("cluster.minutesAgo", { n: m });
    return t("cluster.hoursAgo", { n: Math.round(m / 60) });
  };
  const windowLabel = t(hours === 1 ? "cluster.window1" : hours === 6 ? "cluster.window6" : "cluster.window24");

  return (
    <section className={styles.panel} aria-labelledby="cluster-stats-title">
      <div className={styles.head}>
        <div>
          <h2 id="cluster-stats-title">{t("cluster.statsTitle")}</h2>
          <p className={styles.say}>
            {t("cluster.statsSay", { window: windowLabel, n: nodes.length })}{" "}
            <b>{nf.format(data.total)}</b> {t("cluster.statsSayQueries")}
          </p>
        </div>
        <div className={styles.seg} role="group" aria-label={t("cluster.window")}>
          {WINDOWS.map((h) => (
            <button key={h} type="button" aria-pressed={hours === h} onClick={() => setHours(h)}>
              {t(h === 1 ? "cluster.window1Short" : h === 6 ? "cluster.window6Short" : "cluster.window24Short")}
            </button>
          ))}
        </div>
      </div>

      <div className={styles.shareBar} role="img" aria-label={nodes.map((n) => `${n.name} ${Math.round(n.share * 100)} %`).join(", ")}>
        {nodes.map((n, i) => (
          <i key={n.nodeId} style={{ flexGrow: Math.max(n.share, 0.002), background: TONES[i % TONES.length] }} />
        ))}
      </div>

      <ul className={styles.rows}>
        {nodes.map((n, i) => {
          const spark = sparkOf(n.nodeId);
          return (
            <li key={n.nodeId} className={styles.row}>
              <div className={styles.who}>
                <span className={styles.swatch} style={{ background: TONES[i % TONES.length] }} aria-hidden="true" />
                <div className={styles.whoText}>
                  <b className={styles.name}>{n.name}</b>
                  <span className={styles.tags}>
                    {n.isSelf && <span className={styles.chip}>{t("cluster.thisNode")}</span>}
                    {n.role === "primary" && <span className={styles.chip} data-primary="">{t("cluster.primary")}</span>}
                    {n.role === "follower" && <span className={styles.chip}>{t("cluster.follower")}</span>}
                    {n.version && <span className={styles.ver}>{n.version}</span>}
                  </span>
                </div>
              </div>
              <dl className={styles.figs}>
                <div className={styles.lead}>
                  <dt>{t("cluster.answered")}</dt>
                  <dd>
                    {nf.format(n.total)} <small>{Math.round(n.share * 100)}&#8239;%</small>
                  </dd>
                </div>
                <div>
                  <dt>{t("cluster.blocked")}</dt>
                  <dd>
                    {nf.format(n.blocked)} <small>{pct(n.blocked, n.total)}&#8239;%</small>
                  </dd>
                </div>
                <div>
                  <dt>{t("cluster.cache")}</dt>
                  <dd>
                    {nf.format(n.cached)} <small>{pct(n.cached, n.total)}&#8239;%</small>
                  </dd>
                </div>
                <div>
                  <dt>{t("cluster.upstream")}</dt>
                  <dd>{nf.format(n.upstream)}</dd>
                </div>
                <div>
                  <dt>{t("cluster.median")}</dt>
                  <dd>{n.medianMs == null ? "…" : `${nf1.format(n.medianMs)} ms`}</dd>
                </div>
                <div>
                  <dt>{t("cluster.devices")}</dt>
                  <dd>{nf.format(n.activeClients)}</dd>
                </div>
              </dl>
              <div className={styles.trend}>
                {spark && <Spark node={spark} max={sparkMax} />}
                <span>
                  {n.isSelf
                    ? t("cluster.lastQuery", { ago: ago(n.lastRowMs) })
                    : n.lastSyncMs
                      ? t("cluster.lastSync", { ago: ago(n.lastSyncMs) })
                      : t("cluster.lastQuery", { ago: ago(n.lastRowMs) })}
                </span>
              </div>
            </li>
          );
        })}
      </ul>
      <p className={styles.note}>{t("cluster.statsNote")}</p>
    </section>
  );
}
