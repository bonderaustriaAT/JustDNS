import { useCallback, useEffect, useRef, useState } from "react";

import {
  api,
  type GeoInfo,
  type HistoryCursor,
  type HistoryFilter,
  type PhishingFlag,
  type QueryRow,
  type QuerySource,
  type QueryTransport,
  type ReasonCategory,
} from "./api";
import {
  displayName,
  recordTypeDescription,
  recordTypeLabel,
  responseCodeDescription,
  responseCodeLabel,
  sourceLabel,
} from "./dns";
import { useI18n, type Lang } from "./i18n";

/** How many log entries the page shows at once. */
export const LOG_LIMIT = 100;
/** How often to pull fresh entries while live mode is on. */
const LIVE_REFRESH_MS = 2_000;

/** Time and date formatters for the active locale. Recreated per render of the
 *  hook, which only changes when the locale does. */
function formatters(locale: string) {
  return {
    time: new Intl.DateTimeFormat(locale, {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    }),
    date: new Intl.DateTimeFormat(locale, {
      day: "2-digit",
      month: "2-digit",
    }),
    dateTime: new Intl.DateTimeFormat(locale, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    }),
  };
}

/** How to tint the response-code tag in the list. NXDOMAIN is normal, so it is
 *  "neutral", not an alarm; only a real failure (SERVFAIL) is "danger". A code
 *  that needs no tag at all (a clean NOERROR, or a block that already shows the
 *  "Geblockt" tag) is "none". */
export type RcodeTone = "none" | "neutral" | "danger";

export interface LogRow {
  at_ms: number;
  time: string;
  /** Compact day/month, shown beside the time in the history view where rows
   *  span several days. */
  date: string;
  /** Full date and time for the detail view. */
  fullTime: string;
  client: string;
  /** The device name of the client, when one is set. */
  deviceName?: string;
  /** Client name from a forwarding PTR lookup, only when no device name. */
  ptrName?: string;
  /** Rule name of a conditionally forwarded answer (`forward:<name>`). */
  forwardedVia?: string;
  /** Answering upstream label, absent for forwards, cache, blocks. */
  resolver?: string;
  name: string;
  /** The raw stored name (with trailing dot), as the trace lookup needs it to
   *  match the durable row; `name` is the display form. */
  rawName: string;
  type: string;
  /** The numeric record type, for the trace lookup; `type` is the label. */
  recordTypeNum: number;
  typeDesc?: string;
  /** Raw source, kept for styling; `sourceText` is what we print. */
  source: QuerySource;
  /** How the query came in: plain port 53, DoT or DoH. Absent on rows logged
   *  before this was recorded. */
  transport?: QueryTransport;
  sourceText: string;
  isBlocked: boolean;
  responseCode: number;
  rcode: string;
  rcodeDesc?: string;
  rcodeTone: RcodeTone;
  answers: number;
  /** The IPs the query resolved to, in answer order. */
  addresses: string[];
  /** The distinct countries and networks those addresses resolve into, from the
   *  offline GeoIP database; absent when no database is loaded. */
  networks?: GeoInfo[];
  /** Whether one of this row's networks is watched for its client. Drives the
   *  log highlight and badge. */
  watched?: boolean;
  durationMs: number;
  /** The peer node this row was pulled from, in a cluster; absent for this
   *  node's own queries. */
  origin?: string;
  /** The phishing verdict, present only when the detector fired on this query. */
  phishing?: PhishingFlag;
  /** The reason tag for the row, present only when blocked or warned. */
  reason?: ReasonCategory;
}

function rcodeTone(responseCode: number, isBlocked: boolean): RcodeTone {
  if (isBlocked || responseCode === 0) return "none";
  if (responseCode === 2) return "danger"; // SERVFAIL, a real failure
  return "neutral";
}

/** Stable identity of a row across polls, used to merge fresh live rows into a
 *  list that is already on screen. */
export function rowKeyBase(row: LogRow): string {
  return `${row.at_ms}|${row.client}|${row.rawName}|${row.recordTypeNum}|${row.origin ?? ""}`;
}

/** Rows of `fresh` that `prev` does not hold yet, prepended. Returns `prev`
 *  unchanged when nothing new arrived, so the list does not re-render. */
function mergeNewest(prev: LogRow[], fresh: LogRow[]): LogRow[] {
  const counts = new Map<string, number>();
  for (const row of prev) {
    const key = rowKeyBase(row);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const added: LogRow[] = [];
  for (const row of fresh) {
    const key = rowKeyBase(row);
    const left = counts.get(key) ?? 0;
    if (left > 0) counts.set(key, left - 1);
    else added.push(row);
  }
  if (added.length === 0) return prev;
  return [...added, ...prev];
}

export interface LogsState {
  rows: LogRow[] | null;
  error: string | null;
  loading: boolean;
}

function toLogRow(row: QueryRow, lang: Lang, fmt: ReturnType<typeof formatters>): LogRow {
  const isBlocked = row.source === "blocked";
  return {
    at_ms: row.at_ms,
    time: fmt.time.format(row.at_ms),
    date: fmt.date.format(row.at_ms),
    fullTime: fmt.dateTime.format(row.at_ms),
    client: row.client,
    deviceName: row.device_name,
    ptrName: row.device_name ? undefined : (row.ptrName ?? undefined),
    forwardedVia: row.resolver?.startsWith("forward:")
      ? row.resolver.slice("forward:".length)
      : undefined,
    resolver:
      row.resolver && !row.resolver.startsWith("forward:") ? row.resolver : undefined,
    name: displayName(row.name),
    rawName: row.name,
    type: recordTypeLabel(row.record_type),
    recordTypeNum: row.record_type,
    typeDesc: recordTypeDescription(row.record_type, lang),
    source: row.source,
    transport: row.transport,
    sourceText: sourceLabel(row.source, lang),
    isBlocked,
    responseCode: row.response_code,
    rcode: responseCodeLabel(row.response_code),
    rcodeDesc: responseCodeDescription(row.response_code, lang),
    rcodeTone: rcodeTone(row.response_code, isBlocked),
    answers: row.answers,
    addresses: row.addresses ?? [],
    networks: row.networks,
    watched: row.watched,
    durationMs: row.duration_ms,
    origin: row.origin,
    phishing: row.phishing,
    reason: row.reason,
  };
}

/** Load the newest log entries for `query`, refreshing every couple of seconds
 *  while `live` is on. Entries already on screen stay put during a refetch, so
 *  the list never flashes empty between polls or while a new search resolves.
 *  `enabled` gates the whole hook: the explorer turns it off while a facet
 *  filter is active, so the ring poll stops and the history view takes over. */
export function useLogs(
  query: string,
  live: boolean,
  enabled = true,
  geoCountry?: string,
  geoAsn?: number,
  intervalMs = LIVE_REFRESH_MS,
): LogsState {
  const { lang, t, locale } = useI18n();
  const [state, setState] = useState<LogsState>({
    rows: null,
    error: null,
    loading: true,
  });

  useEffect(() => {
    if (!enabled) {
      // Idle while the history view owns the screen; drop any stale ring rows.
      setState({ rows: null, error: null, loading: false });
      return;
    }
    let active = true;
    const controller = new AbortController();
    const fmt = formatters(locale);
    const geo =
      geoCountry || geoAsn != null ? { country: geoCountry, asn: geoAsn } : undefined;

    async function load() {
      try {
        const rows = await api.queries(LOG_LIMIT, query, controller.signal, geo);
        if (!active) return;
        setState({
          rows: rows.map((row) => toLogRow(row, lang, fmt)),
          error: null,
          loading: false,
        });
      } catch (error) {
        if (!active || controller.signal.aborted) return;
        setState((prev) => ({
          rows: prev.rows,
          error: error instanceof Error ? error.message : t("common.unknownError"),
          loading: false,
        }));
      }
    }

    // Next poll only after the previous one finished: no overlap, no
    // out-of-order responses.
    let timer: number | undefined;
    const tick = async () => {
      await load();
      if (active && live) timer = window.setTimeout(tick, intervalMs);
    };
    void tick();
    return () => {
      active = false;
      controller.abort();
      if (timer !== undefined) window.clearTimeout(timer);
    };
    // `lang`/`locale` are in the deps so the labels and the time formatting are
    // rebuilt in the new language when the user switches. `geoCountry`/`geoAsn`
    // are primitives so a changed geo filter re-runs the poll without an object
    // identity re-triggering it every render.
  }, [query, live, enabled, geoCountry, geoAsn, intervalMs, lang, locale, t]);

  return state;
}

/** The history explorer's state: a growing list of pages, whether another page
 *  can be loaded, and the actions to load it. */
export interface HistoryState {
  rows: LogRow[] | null;
  error: string | null;
  /** The first page is loading (the list is empty or being replaced). */
  loading: boolean;
  /** A further page is being appended (the list already has rows). */
  loadingMore: boolean;
  /** Another page can be fetched. */
  hasMore: boolean;
  /** Fetch and append the next page. A no-op while a load is in flight. */
  loadMore: () => void;
}

/** Read the **full durable history** (DuckDB) for `filter`, newest first, a page
 *  at a time. Changing the filter (or the language) resets to the first page;
 *  `loadMore` appends the next, following the keyset cursor so paging stays
 *  correct past the live ring and across equal timestamps. `enabled` turns the
 *  hook off (and clears it) while the live ring view is the one on screen.
 *
 *  `filter` must be referentially stable between renders (memoise it in the
 *  caller), since its identity is what re-triggers the first-page load.
 *
 *  With `live` on, the first page is refetched on the live interval and new
 *  rows are prepended, so a filtered view keeps growing at the top while
 *  already loaded older pages stay put. */
export function useHistory(filter: HistoryFilter, enabled: boolean, live = false): HistoryState {
  const { lang, t, locale } = useI18n();
  const [rows, setRows] = useState<LogRow[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [cursor, setCursor] = useState<HistoryCursor | null>(null);

  // Bumped on every reset so a slow in-flight fetch from an older filter can
  // tell it has been superseded and drop its result.
  const epochRef = useRef(0);
  // The current locale's formatters, kept fresh for `loadMore` (which runs
  // outside the effect and would otherwise capture a stale copy).
  const fmtRef = useRef(formatters(locale));
  fmtRef.current = formatters(locale);

  useEffect(() => {
    if (!enabled) {
      epochRef.current += 1; // cancel any in-flight load
      setRows(null);
      setError(null);
      setLoading(false);
      setLoadingMore(false);
      setCursor(null);
      return;
    }
    const epoch = (epochRef.current += 1);
    const controller = new AbortController();
    setLoading(true);
    // A superseded loadMore drops its result without resetting this.
    setLoadingMore(false);
    setError(null);
    (async () => {
      try {
        const page = await api.queriesHistory(filter, null, LOG_LIMIT, controller.signal);
        if (epochRef.current !== epoch) return;
        setRows(page.rows.map((row) => toLogRow(row, lang, fmtRef.current)));
        setCursor(page.nextBefore ?? null);
        setLoading(false);
      } catch (err) {
        if (controller.signal.aborted || epochRef.current !== epoch) return;
        setError(err instanceof Error ? err.message : t("common.unknownError"));
        setLoading(false);
      }
    })();
    return () => controller.abort();
  }, [filter, enabled, lang, locale, t]);

  // Live refresh: poll the first page and prepend what is new. Only runs once
  // the first page is there, so it never races the initial load.
  useEffect(() => {
    if (!enabled || !live) return;
    let active = true;
    let timer: number | undefined;
    const controller = new AbortController();
    const run = async () => {
      const epoch = epochRef.current;
      try {
        const page = await api.queriesHistory(filter, null, LOG_LIMIT, controller.signal);
        if (!active || epochRef.current !== epoch) return;
        const fresh = page.rows.map((row) => toLogRow(row, lang, fmtRef.current));
        setRows((prev) => (prev === null ? prev : mergeNewest(prev, fresh)));
      } catch {
        // A failed poll keeps the list; the next tick tries again.
      }
      if (active) timer = window.setTimeout(run, LIVE_REFRESH_MS);
    };
    timer = window.setTimeout(run, LIVE_REFRESH_MS);
    return () => {
      active = false;
      controller.abort();
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [enabled, live, filter, lang, locale]);

  const loadMore = useCallback(() => {
    if (!enabled || loading || loadingMore || !cursor) return;
    const epoch = epochRef.current;
    const controller = new AbortController();
    setLoadingMore(true);
    (async () => {
      try {
        const page = await api.queriesHistory(filter, cursor, LOG_LIMIT, controller.signal);
        if (epochRef.current !== epoch) return;
        setRows((prev) => [
          ...(prev ?? []),
          ...page.rows.map((row) => toLogRow(row, lang, fmtRef.current)),
        ]);
        setCursor(page.nextBefore ?? null);
        setLoadingMore(false);
      } catch (err) {
        if (controller.signal.aborted || epochRef.current !== epoch) return;
        setError(err instanceof Error ? err.message : t("common.unknownError"));
        setLoadingMore(false);
      }
    })();
  }, [enabled, loading, loadingMore, cursor, filter, lang, t]);

  return { rows, error, loading, loadingMore, hasMore: cursor !== null, loadMore };
}
