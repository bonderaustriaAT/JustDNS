import { useCallback, useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";

import { BlockingPause } from "../components/BlockingPause";
import { DayClock, clockRangeText, type ClockMode, type ClockRange } from "../components/DayClock";
import { Seg } from "../components/Seg";
import { WhatsNew } from "../components/WhatsNew";
import { api, type RangeStats, type QuerySource, type ResolverStat } from "../lib/api";
import { RECURSIVE_RESOLVER, resolverLabel } from "../lib/dns";
import { useBlockingPause } from "../lib/useBlockingPause";
import { useI18n } from "../lib/i18n";
import { ICONS } from "../lib/icons";
import { onSessionReset } from "../lib/sessionCache";
import { useOverview } from "../lib/useOverview";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import styles from "./Overview.module.css";

type RateUnit = "sec" | "min";
const RATE_UNIT_KEY = "justdns.rateUnit";
const MODE_KEY = "justdns.clockMode";
const NODE_KEY = "justdns.clockNode";
const RANGE_DEBOUNCE_MS = 220;
const DAY_RANGE_REFRESH_MS = 30_000;

function readKey<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const value = localStorage.getItem(key);
    return value && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
  } catch {
    return fallback;
  }
}

function writeKey(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* storage blocked */
  }
}

function hms(ms: number): string {
  const d = new Date(ms);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

function Mark({ kind, label }: { kind: QuerySource; label: string }) {
  return (
    <span className={styles.mark} data-kind={kind}>
      <i aria-hidden="true" />
      {label}
    </span>
  );
}

/** Rekursiv an: rekursiv oben (auch ohne Antworten), Upstreams darunter. */
function resolverRows(all: ResolverStat[], recursiveOn: boolean) {
  if (!recursiveOn) return { pinned: null, rest: all.slice(0, 4) };
  const pinned = all.find((r) => r.resolver === RECURSIVE_RESOLVER) ?? {
    resolver: RECURSIVE_RESOLVER,
    count: 0,
    avg_duration_ms: 0,
    median_duration_ms: 0,
    p95_duration_ms: 0,
  };
  return { pinned, rest: all.filter((r) => r.resolver !== RECURSIVE_RESOLVER).slice(0, 3) };
}

/** 24-h-Zahlen je Node, modulweit fuer sofortige Anzeige nach Tabwechsel. */
const dayStatsCache = new Map<string, RangeStats>();
onSessionReset(() => dayStatsCache.clear());

export function Overview() {
  const { t, locale } = useI18n();
  const { saved: savedSettings, loaded: settingsLoaded } = useSettings();
  const recursiveOn = settingsLoaded && savedSettings.recursiveEnabled;
  const { isAdmin, canEdit } = useAuth();
  const [node, setNode] = useState<string>(() => {
    try {
      return localStorage.getItem(NODE_KEY) || "all";
    } catch {
      return "all";
    }
  });
  const { data, error, loading } = useOverview(node);
  const { untilMs, isPaused, setUntilMs } = useBlockingPause();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const nf1 = useMemo(
    () => new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    [locale],
  );

  const [rateUnit, setRateUnit] = useState<RateUnit>(() => readKey(RATE_UNIT_KEY, ["sec", "min"], "sec"));
  const [mode, setMode] = useState<ClockMode>(() => readKey(MODE_KEY, ["h", "q"], "h"));
  const [showPause, setShowPause] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const [range, setRange] = useState<ClockRange | null>(null);
  const [pinned, setPinned] = useState(false);
  const [rangeStats, setRangeStats] = useState<RangeStats | null>(null);
  const [dayStats, setDayStats] = useState<RangeStats | null>(() => dayStatsCache.get(node) ?? null);
  const [clearToken, setClearToken] = useState(0);
  const [allowed, setAllowed] = useState<Record<string, boolean>>({});
  const [allowBusy, setAllowBusy] = useState(false);
  const [allowError, setAllowError] = useState(false);
  // Ohne Blockliste filtert nichts: Hero sagt das statt „geschützt“.
  const [noLists, setNoLists] = useState(false);

  useEffect(() => {
    const ctrl = new AbortController();
    api
      .lists(ctrl.signal)
      .then((view) => setNoLists(view.blockActive === 0))
      .catch(() => {});
    return () => ctrl.abort();
  }, []);

  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 1_000);
    return () => window.clearInterval(id);
  }, []);

  const pickNode = (next: string) => {
    setNode(next);
    writeKey(NODE_KEY, next);
    setRange(null);
  };
  const pickMode = (next: ClockMode) => {
    setMode(next);
    writeKey(MODE_KEY, next);
  };
  const toggleUnit = () => {
    const next = rateUnit === "min" ? "sec" : "min";
    setRateUnit(next);
    writeKey(RATE_UNIT_KEY, next);
  };

  // 24 h figures for the chosen scope.
  useEffect(() => {
    const controller = new AbortController();
    let timer = 0;
    const load = async () => {
      try {
        const to = Date.now();
        const stats = await api.statsRange(to - 86_400_000, to, node, controller.signal);
        dayStatsCache.set(node, stats);
        setDayStats(stats);
      } catch {
        /* keep last figures */
      }
      if (controller.signal.aborted) return;
      timer = window.setTimeout(load, DAY_RANGE_REFRESH_MS);
    };
    void load();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [node]);

  // Selected range, debounced so hovering does not flood the server.
  // Open end ("now") keyed without the moving end, no refetch per second.
  const rangeKey = range ? `${range.fromMs}-${range.toNow ? "now" : range.toMs}` : "";
  useEffect(() => {
    setRangeStats(null);
    if (!range) return;
    const controller = new AbortController();
    const id = window.setTimeout(() => {
      api
        .statsRange(range.fromMs, range.toNow ? Date.now() : range.toMs, node, controller.signal)
        .then(setRangeStats)
        .catch(() => undefined);
    }, RANGE_DEBOUNCE_MS);
    return () => {
      controller.abort();
      window.clearTimeout(id);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rangeKey, node]);

  const onRange = useCallback((next: ClockRange | null, isPinned: boolean) => {
    setRange(next);
    setPinned(isPinned);
  }, []);

  const allow = async (domain: string) => {
    setAllowBusy(true);
    setAllowError(false);
    try {
      await api.addAllow(domain);
      setAllowed((prev) => ({ ...prev, [domain]: true }));
    } catch {
      setAllowError(true);
    } finally {
      setAllowBusy(false);
    }
  };

  if (!data) {
    return (
      <div className={styles.page}>
        <p className={styles.loading}>
          {error ? t("overview.unreachable", { error }) : loading ? t("overview.loading") : t("common.noData")}
        </p>
      </div>
    );
  }

  const slots = data.clock?.slots ?? [];
  const day = slots.reduce(
    (acc, s) => ({ total: acc.total + s.total, blocked: acc.blocked + s.blocked, cached: acc.cached + s.cached }),
    { total: 0, blocked: 0, cached: 0 },
  );
  const activeDevices = dayStats?.activeClients ?? data.activeClients;
  const median = dayStats?.medianMs ?? (data.day.total ? data.day.medianDurationMs : null);

  const rate = data.liveRatePerSec;
  const rateText =
    rate == null ? "…" : rateUnit === "min" ? nf.format(Math.round(rate * 60)) : nf1.format(rate);

  const cluster = data.cluster;
  const clusterNodes = cluster?.haEnabled ? cluster.nodes : [];
  const multiNode = clusterNodes.length > 1;
  // Stale stored node (cluster dissolved, node removed): back to all.
  if (
    cluster &&
    node !== "all" &&
    (!multiNode || (node !== "local" && !clusterNodes.some((n) => !n.isSelf && n.nodeId === node)))
  ) {
    queueMicrotask(() => pickNode("all"));
  }
  // Sync status: current members only, not former nodes still in the log window.
  const memberNodes = clusterNodes.filter((n) => n.isSelf || n.url);
  const syncedNodes = memberNodes.filter((n) => n.isSelf || (n.lastSyncMs && now - n.lastSyncMs < 120_000)).length;

  const listStats = range ? rangeStats : dayStats;
  const periodLabel = range
    ? clockRangeText(range, t, (ms) =>
        new Date(ms).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" }),
      )
    : t("overview.period24h");

  const topDevices = listStats?.topClients ?? [];
  const topBlocked = (listStats?.topBlocked ?? []).map((d) => ({ ...d, name: d.name.replace(/\.$/, "") }));
  const maxDev = topDevices[0]?.count || 1;
  const maxDom = topBlocked[0]?.count || 1;
  const last = data.lastBlocked;
  const freed = last ? allowed[last.domain] : false;

  return (
    <div className={styles.page}>
      <WhatsNew />
      <section className={styles.stage}>
        <div className={styles.hero}>
          <h1 className={styles.title}>
            {isPaused ? t("overview.heroPaused") : t("overview.heroLine1")}
            <br />
            {isPaused
              ? t("overview.heroPaused2")
              : noLists
                ? t("overview.heroNoLists")
                : t("overview.heroLine2")}
            <span className={styles.titleDot}>.</span>
          </h1>
          {!isPaused && noLists && (
            <p className={styles.say}>
              {t("overview.heroNoListsHint")} <Link to="/listen/fertige">{t("nav.listsPresets")}</Link>
            </p>
          )}
          <p className={styles.say}>
            {t("overview.sayPrefix")} <b>{nf.format(day.total)}</b> {t("overview.sayQueries")}{" "}
            <b>{nf.format(day.blocked)}</b> {t("overview.sayBlocked")}
            {median != null && (
              <>
                {" "}
                {t("overview.sayMedian")} <b>{nf1.format(median)}&#8239;ms</b>.
              </>
            )}
          </p>
          <div className={styles.heroAct}>
            {isAdmin && (
              <button
                type="button"
                className={styles.primary}
                aria-expanded={showPause || isPaused}
                onClick={() => setShowPause((v) => !v)}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M9 6v12M15 6v12" />
                </svg>
                {isPaused ? t("overview.pauseRunning") : t("overview.pause")}
              </button>
            )}
            <Link className={styles.ghost} to="/protokoll">
              {t("overview.openLog")}
            </Link>
            {memberNodes.length > 1 && (
              <span className={styles.heroNote}>
                <i aria-hidden="true" data-ok={syncedNodes === memberNodes.length || undefined} />
                {syncedNodes === memberNodes.length
                  ? t("overview.clusterAllSynced", { n: memberNodes.length })
                  : t("overview.clusterSomeBehind", { n: memberNodes.length, ok: syncedNodes })}
              </span>
            )}
          </div>
          {isAdmin && (showPause || isPaused) && (
            <div className={styles.pause}>
              <BlockingPause untilMs={untilMs} onChange={setUntilMs} />
            </div>
          )}
        </div>

        <div className={styles.dialWrap}>
          <DayClock
            slots={slots}
            mode={mode}
            rangeMedianMs={rangeStats?.medianMs ?? null}
            liveTotal={node === "all" || node === "local" ? data.total : undefined}
            liveBlocked={node === "all" || node === "local" ? data.blocked : undefined}
            onRange={onRange}
            clearToken={clearToken}
            ariaLabel={t("clock.aria")}
            idle={
              <>
                <b className={styles.clk}>
                  {new Date(now).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}
                </b>
                <span className={styles.rate}>
                  <b>{rateText}</b> {t("clock.queriesWord")}{" "}
                  <button type="button" className={styles.unit} onClick={toggleUnit} title={t("clock.unitSwitch")}>
                    {rateUnit === "min" ? t("clock.perMinute") : t("clock.perSecond")}
                  </button>
                </span>
              </>
            }
          />
        </div>

        <div className={styles.dlow}>
          <div className={styles.dtool}>
            <Seg
              ariaLabel={t("clock.resolution")}
              value={mode}
              onChange={pickMode}
              options={[
                { value: "h", label: t("clock.hours") },
                { value: "q", label: t("clock.quarters") },
              ]}
            />
            {multiNode && (
              <Seg
                ariaLabel={t("clock.nodeScope")}
                value={node}
                onChange={pickNode}
                options={[
                  { value: "all", label: t("clock.allNodes") },
                  ...clusterNodes.map((n) => ({
                    value: n.isSelf ? "local" : n.nodeId,
                    label: n.name,
                    mono: true,
                  })),
                ]}
              />
            )}
            <span className={styles.dkey}>
              <svg viewBox="0 0 56 12" aria-hidden="true">
                <rect className={styles.keyB} x="0" y="2" width="14" height="8" rx="1" />
                <rect className={styles.keyT} x="16" y="2" width="40" height="8" rx="3" />
              </svg>
              <span>{t("clock.legend")}</span>
            </span>
            {pinned && (
              <button type="button" className={styles.back} onClick={() => setClearToken((v) => v + 1)}>
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3" />
                </svg>
                {t("clock.backToNow")}
              </button>
            )}
          </div>
          <p className={styles.dnote}>{mode === "h" ? t("clock.hintHours") : t("clock.hintQuarters")}</p>
          {data.clock?.firstDataMs != null && data.clock.firstDataMs > data.clock.fromMs && (
            <p className={styles.dnote}>{t("clock.partialData")}</p>
          )}
          <div className={styles.under} data-period={range ? "" : undefined}>
            <div>
              <h2>
                {t("overview.topDevices")}
                <span>{periodLabel}</span>
              </h2>
              <ol className={styles.rank}>
                {topDevices.length === 0 && <li className={styles.none}>{t("overview.noDevicesPeriod")}</li>}
                {topDevices.map((d) => {
                  const share = d.count ? d.blocked / d.count : 0;
                  return (
                    <li key={d.client}>
                      <div className={styles.rankRow}>
                        <span className={styles.rankName} title={d.name ? d.client : undefined}>
                          {d.name ?? d.client}
                        </span>
                        <span className={styles.rankCount}>{nf.format(d.count)}</span>
                      </div>
                      <div className={styles.split}>
                        <div className={styles.barTrack} style={{ inlineSize: `${(d.count / maxDev) * 100}%` }}>
                          <i className={styles.ok} style={{ flex: 1 - share }} />
                          <i style={{ flex: share }} />
                        </div>
                        <small>{t("overview.blockedPct", { pct: Math.round(share * 100) })}</small>
                      </div>
                    </li>
                  );
                })}
              </ol>
            </div>
            <div>
              <h2>
                <Link to="/protokoll">{t("overview.topBlocked")}</Link>
                <span>{periodLabel}</span>
              </h2>
              <ol className={styles.rank}>
                {topBlocked.length === 0 && <li className={styles.none}>{t("overview.noBlockedPeriod")}</li>}
                {topBlocked.map((d) => (
                  <li key={d.name}>
                    <Link className={styles.rankRow} to={`/protokoll?q=${encodeURIComponent(d.name)}`}>
                      <span className={`${styles.rankName} ${styles.mono}`}>{d.name}</span>
                      <span className={styles.rankCount}>{nf.format(d.count)}</span>
                    </Link>
                    <div className={styles.barTrack} style={{ inlineSize: `${(d.count / maxDom) * 100}%` }}>
                      <i />
                    </div>
                  </li>
                ))}
              </ol>
            </div>
          </div>
        </div>

        <section className={styles.stream} aria-labelledby="ov-recent">
          <div className={styles.ph}>
            <h2 id="ov-recent">
              <i className={styles.liveDot} aria-hidden="true" />
              {t("overview.justNow")}
            </h2>
            <Link className={styles.link} to="/protokoll">
              {t("overview.fullLog")}
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="m9 6 6 6-6 6" />
              </svg>
            </Link>
          </div>
          {data.recent.length === 0 ? (
            <p className={styles.none}>{t("overview.noneRecorded")}</p>
          ) : (
            <ol className={styles.streamList}>
              {data.recent.map((row) => (
                <li key={`${row.atMs}-${row.name}-${row.client}`}>
                  <span className={styles.st}>{hms(row.atMs)}</span>
                  <span className={styles.sd}>
                    <span className={row.kind === "blocked" ? styles.struck : undefined}>{row.name}</span>
                  </span>
                  <Mark kind={row.kind} label={row.source} />
                  <span className={styles.who} title={row.clientTitle}>
                    {row.client}
                  </span>
                </li>
              ))}
            </ol>
          )}
        </section>
      </section>

      <p className={styles.nums}>
        {t("overview.numsTotal")} <b>{nf.format(data.total)}</b> {t("overview.numsQueries")}{" "}
        <b>{nf.format(data.total - data.blocked)}</b> {t("overview.numsAllowed")} (
        {t("overview.numsOfWhich")} <b>{nf.format(data.cacheHits)}</b> {t("overview.numsFromCache")}
        {data.local > 0 && (
          <>
            , <b>{nf.format(data.local)}</b> {t("overview.numsLocal")}
          </>
        )}
        ), <b>{nf.format(data.blocked)}</b> {t("overview.numsBlocked2")}{" "}
        <b>{nf.format(activeDevices)}</b>{" "}
        {t(activeDevices === 1 ? "overview.numsDevice" : "overview.numsDevices")}
      </p>

      {last && (
        <section className={styles.fbar} aria-labelledby="ov-last">
          <div className={styles.fbHead}>
            <h2 id="ov-last">{t("overview.lastBlocked")}</h2>
            <span>
              <b>{nf.format(day.blocked)}</b> {t("overview.last24Short")}
            </span>
          </div>
          <div className={styles.fbBody} key={`${last.atMs}-${last.domain}`}>
            <div className={styles.fbText}>
              <p className={styles.fbDom}>{last.domain}</p>
              <p className={styles.fbWhy}>
                {t("overview.lastBlockedWhy", { client: last.client, time: hms(last.atMs) })}
              </p>
            </div>
            <div className={styles.fbAct}>
              {canEdit &&
                (freed ? (
                  <span className={styles.freed}>{t("overview.allowedNow")}</span>
                ) : (
                  <button
                    type="button"
                    className={styles.primary}
                    disabled={allowBusy}
                    onClick={() => void allow(last.domain)}
                  >
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                      <path d="m5 12 5 5 9-10" />
                    </svg>
                    {t("overview.allow")}
                  </button>
                ))}
              <Link className={styles.ghost} to={`/protokoll?q=${encodeURIComponent(last.domain)}`}>
                {t("overview.viewInLog")}
              </Link>
              {allowError && (
                <span className={styles.allowError} role="alert">
                  {t("common.saveFailed")}
                </span>
              )}
            </div>
          </div>
        </section>
      )}

      <div className={styles.lower}>
        <section className={styles.sec}>
          <h2>{t("overview.protectionTitle")}</h2>
          <p>{t("overview.protectionText")}</p>
          <ul className={styles.rows}>
            {(
              [
                ["/listen/url", "lists", "overview.rowLists", "overview.rowListsSub"],
                ["/phishing", "phishing", "overview.rowPhishing", "overview.rowPhishingSub"],
                ["/dnssec", "dnssec", "overview.rowDnssec", "overview.rowDnssecSub"],
                ["/privatsphaere", "privacy", "overview.rowPrivacy", "overview.rowPrivacySub"],
              ] as const
            ).map(([to, icon, title, sub]) => (
              <li key={to}>
                <Link to={to}>
                  <span className={styles.gl}>{ICONS[icon]}</span>
                  <span className={styles.tx}>
                    <b>{t(title)}</b>
                    <span>{t(sub)}</span>
                  </span>
                  <svg className={styles.chev} viewBox="0 0 24 24" aria-hidden="true">
                    <path d="m9 6 6 6-6 6" />
                  </svg>
                </Link>
              </li>
            ))}
          </ul>
        </section>

        {multiNode && (
          <section className={styles.sec}>
            <h2>{t("overview.clusterTitle")}</h2>
            <p>{t("overview.clusterText")}</p>
            <ul className={styles.rows}>
              {clusterNodes.map((n) => (
                <li key={n.nodeId}>
                  <Link to={isAdmin ? "/ha" : "/"} className={styles.nodeRow}>
                    <span className={styles.nodeDot} data-ok={n.isSelf || (n.lastSyncMs != null && now - n.lastSyncMs < 120_000) || undefined} />
                    <span className={styles.tx}>
                      <b className={styles.mono}>{n.name}</b>
                      <span>
                        {n.role === "primary" ? t("overview.nodePrimary") : t("overview.nodeFollower")}
                        {", "}
                        {t("overview.nodeAnswered", { n: nf.format(n.total) })}
                      </span>
                    </span>
                    <span className={styles.share}>
                      <i style={{ inlineSize: `${Math.round(n.share * 100)}%` }} />
                    </span>
                    <span className={styles.v}>{Math.round(n.share * 100)}&#8239;%</span>
                  </Link>
                </li>
              ))}
            </ul>
          </section>
        )}

        <section className={styles.sec}>
          <h2>{t("overview.resolvers")}</h2>
          <p>{t("overview.resolversText")}</p>
          {(() => {
            const { pinned, rest } = resolverRows(data.resolvers, recursiveOn);
            if (!pinned && rest.length === 0) return <p className={styles.none}>{t("overview.noResolvers")}</p>;
            const shown = pinned ? [pinned, ...rest] : rest;
            const maxMs = Math.max(...shown.map((x) => x.median_duration_ms), 1);
            const row = (r: ResolverStat, earlier: boolean) => (
              <li key={r.resolver} title={t("overview.resolverP95Title", { n: nf1.format(r.p95_duration_ms) })}>
                <span className={styles.tx}>
                  <b>{resolverLabel(r.resolver)}</b>
                  <span>
                    {r.count === 0
                      ? t("overview.resolverNoAnswersYet")
                      : earlier
                        ? t("overview.resolverAnswersEarlier", { n: nf.format(r.count) })
                        : t("overview.resolverAnswers", { n: nf.format(r.count) })}
                  </span>
                </span>
                <span className={styles.share}>
                  <i style={{ inlineSize: `${Math.round((r.median_duration_ms / maxMs) * 100)}%` }} />
                </span>
                <span className={styles.v}>{r.count === 0 ? "" : <>{nf1.format(r.median_duration_ms)}&#8239;ms</>}</span>
              </li>
            );
            return (
              <ul className={styles.rows}>
                {pinned ? row(pinned, false) : null}
                {pinned && rest.length > 0 ? (
                  <li className={styles.rowsNote}>{t("overview.resolversEarlierNote")}</li>
                ) : null}
                {rest.map((r) => row(r, pinned !== null))}
              </ul>
            );
          })()}
        </section>
      </div>
    </div>
  );
}
