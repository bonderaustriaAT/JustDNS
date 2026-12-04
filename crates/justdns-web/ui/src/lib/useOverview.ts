import { useEffect, useRef, useState } from "react";

import {
  api,
  type ClientCount,
  type ClockStats,
  type ClusterStats,
  type QueryRow,
  type QuerySource,
  type DayStats,
  type ResolverStat,
} from "./api";
import { displayName, recordTypeLabel, sourceLabel } from "./dns";
import { useI18n, type Lang } from "./i18n";

const REFRESH_MS = 5_000;
const RECENT_LIMIT = 5;
/** Rows fetched to find the latest block next to the recent stream. */
const FEED_LIMIT = 40;
/** Clock and cluster figures change slowly and are cached server side. */
const SLOW_REFRESH_MS = 30_000;
/** Weight of the newest sample in the live-rate EMA (the rest carries the
 *  previous value), so the figure steadies instead of jumping each poll. */
const RATE_SMOOTHING = 0.5;

export interface RecentQuery {
  name: string;
  /** What to show for the client: its device name if set, else the address. */
  client: string;
  /** The raw address, as a tooltip when a device name is shown instead. */
  clientTitle?: string;
  type: string;
  source: string;
  kind: QuerySource;
  atMs: number;
  secondsAgo: number;
  /** Raw name without the trailing dot, for actions like allowing it. */
  domain: string;
}

export interface DayFigures {
  total: number;
  blocked: number;
  /** Handling time across all queries: mean, median and p95. */
  avgDurationMs: number;
  medianDurationMs: number;
  p95DurationMs: number;
}

export interface OverviewData {
  total: number;
  blocked: number;
  cacheRate: number;
  activeClients: number;
  /** Queries per hour over the last 24 hours, oldest first. */
  recent: RecentQuery[];
  /** Smoothed query rate per second, or null until two samples are in. */
  liveRatePerSec: number | null;
  /** Last-24h totals. */
  day: DayFigures;
  /** Busiest clients over the last 24h, most queries first. */
  topClients: ClientCount[];
  /** Newest blocked query among the latest rows, if any. */
  lastBlocked: RecentQuery | null;
  /** Day clock slots for the chosen node scope, null until loaded. */
  clock: ClockStats | null;
  /** Per-node figures, null when unavailable. */
  cluster: ClusterStats | null;
  /** Upstream resolvers that answered over the last 24h, busiest first, with
   *  their response-time figures. Empty on a cache-only instance. */
  resolvers: ResolverStat[];
}

export interface OverviewState {
  data: OverviewData | null;
  error: string | null;
  loading: boolean;
}

function toRecent(rows: QueryRow[], lang: Lang): RecentQuery[] {
  const now = Date.now();
  return rows.map((row) => ({
    name: displayName(row.name),
    client: row.device_name ?? row.client,
    clientTitle: row.device_name ? row.client : undefined,
    type: recordTypeLabel(row.record_type),
    source: sourceLabel(row.source, lang),
    kind: row.source,
    atMs: row.at_ms,
    domain: displayName(row.name),
    secondsAgo: Math.max(0, Math.round((now - row.at_ms) / 1000)),
  }));
}

export function useOverview(node = "all"): OverviewState {
  const { lang, t } = useI18n();
  const [state, setState] = useState<OverviewState>({
    data: null,
    error: null,
    loading: true,
  });

  // The live rate is the change in the cumulative total between two polls. The
  // previous sample and the smoothed rate ride in refs so they survive re-renders
  // but reset when the effect re-runs (e.g. on a language switch).
  const sampleRef = useRef<{ total: number; at: number } | null>(null);
  const rateRef = useRef<number | null>(null);
  const slowRef = useRef<{
    at: number;
    node: string;
    clock: ClockStats | null;
    cluster: ClusterStats | null;
    statsDay: DayStats | null;
    resolvers: ResolverStat[];
  }>({ at: 0, node, clock: null, cluster: null, statsDay: null, resolvers: [] });

  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    sampleRef.current = null;
    rateRef.current = null;

    async function load() {
      try {
        const slow = slowRef.current;
        const slowDue = slow.node !== node || Date.now() - slow.at > SLOW_REFRESH_MS;
        const sameNode = slow.node === node;
        // 24 h figures change slowly: refreshed with the clock, not every tick.
        const [stats, queries, statsDay, resolvers, clock, cluster] = await Promise.all([
          api.stats(controller.signal),
          api.queries(FEED_LIMIT, "", controller.signal),
          slowDue || !slow.statsDay ? api.statsDay(controller.signal) : slow.statsDay,
          slowDue ? api.resolverStats(controller.signal).catch(() => slow.resolvers) : slow.resolvers,
          slowDue
            ? api.statsClock(node, controller.signal).catch(() => (sameNode ? slow.clock : null))
            : slow.clock,
          slowDue ? api.clusterStats(undefined, undefined, controller.signal).catch(() => null) : slow.cluster,
        ]);
        if (!active) return;
        if (slowDue) slowRef.current = { at: Date.now(), node, clock, cluster, statsDay, resolvers };
        const feed = toRecent(queries, lang);

        // Derive the per-second rate from the delta since the last sample, then
        // smooth it so the gauge does not jump; null until a second sample is in.
        const now = Date.now();
        const prev = sampleRef.current;
        let liveRatePerSec: number | null = null;
        if (prev && now > prev.at) {
          const instant = Math.max(0, stats.total - prev.total) / ((now - prev.at) / 1000);
          const smoothed =
            rateRef.current == null
              ? instant
              : rateRef.current * (1 - RATE_SMOOTHING) + instant * RATE_SMOOTHING;
          rateRef.current = smoothed;
          liveRatePerSec = smoothed;
        }
        sampleRef.current = { total: stats.total, at: now };

        setState({
          data: {
            total: stats.total,
            blocked: stats.blocked,
            cacheRate: stats.total === 0 ? 0 : Math.round((stats.cache_hits / stats.total) * 100),
            activeClients: stats.active_clients,
            recent: feed.slice(0, RECENT_LIMIT),
            lastBlocked: feed.find((row) => row.kind === "blocked") ?? null,
            clock,
            cluster,
            liveRatePerSec,
            day: {
              total: statsDay.total,
              blocked: statsDay.blocked,
              avgDurationMs: statsDay.avg_duration_ms,
              medianDurationMs: statsDay.median_duration_ms,
              p95DurationMs: statsDay.p95_duration_ms,
            },
            topClients: statsDay.top_clients,
            resolvers,
          },
          error: null,
          loading: false,
        });
      } catch (error) {
        if (!active || controller.signal.aborted) return;
        setState((prev) => ({
          data: prev.data,
          error: error instanceof Error ? error.message : t("common.unknownError"),
          loading: false,
        }));
      }
    }

    // Chained: next poll only after the previous finished (no overlap, no
    // out-of-order samples skewing the rate).
    let timer: number | undefined;
    const tick = async () => {
      await load();
      if (active) timer = window.setTimeout(tick, REFRESH_MS);
    };
    void tick();
    return () => {
      active = false;
      controller.abort();
      if (timer !== undefined) window.clearTimeout(timer);
    };
    // `lang` is in the deps so the precomputed source/type labels on the recent
    // rows are rebuilt in the new language when the user switches.
  }, [lang, t, node]);

  return state;
}
