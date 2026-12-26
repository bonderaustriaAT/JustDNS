import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link, useSearchParams } from "react-router-dom";

import { Toggle } from "../components/Toggle";
import {
  api,
  type ClientRow,
  type Group,
  type HistoryFilter,
  type NodeInfo,
  type PhishingQuery,
  type QuerySource,
  type QueryTransport,
  type ResolverStat,
} from "../lib/api";
import {
  RECORD_TYPES,
  RECURSIVE_RESOLVER,
  RESPONSE_CODES,
  recordTypeLabel,
  resolverLabel,
  responseCodeLabel,
  sourceLabel,
  transportLabel,
} from "../lib/dns";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { REASON_KEY } from "../lib/trace";
import { LOG_LIMIT, rowKeyBase, useHistory, useLogs, type LogRow } from "../lib/useLogs";
import { useAuth } from "../state/auth";
import { LogDetail } from "./LogDetail";
import { LogExport } from "./LogExport";
import { LogPurge } from "./LogPurge";
import styles from "./Logs.module.css";

/** Wait this long after the last keystroke before filtering, so typing a word
 *  does not fire a request per character. */
const SEARCH_DEBOUNCE_MS = 250;
const PULSE_REFRESH_MS = 10_000;

/** All transport facets, for the chips in the filter panel. */
const TRANSPORT_FACETS: QueryTransport[] = ["plain", "dot", "doh"];

/** All source facets, for the fine-grained chips in the filter panel. */
const SOURCE_FACETS: QuerySource[] = ["blocked", "cache", "upstream", "local", "rewrite"];

/** The decision segments above the table. Each maps to a set of source facets;
 *  "Erlaubt" covers both upstream and local answers. */
const SEGMENTS: { id: Decision | "all"; sources: QuerySource[]; label: MessageKey }[] = [
  { id: "all", sources: [], label: "logs.hz.segAll" },
  { id: "block", sources: ["blocked"], label: "source.blocked" },
  { id: "ok", sources: ["upstream", "local"], label: "logs.hz.allowed" },
  { id: "cache", sources: ["cache"], label: "source.cache" },
  { id: "rewrite", sources: ["rewrite"], label: "source.rewrite" },
];

/** The phishing filter options, in the order the menu lists them. `null` is
 *  "no phishing filter". */
const PHISHING_OPTIONS: (PhishingQuery | null)[] = [null, "any", "warn", "block"];

const RECORD_TYPE_OPTIONS = Object.keys(RECORD_TYPES)
  .map(Number)
  .sort((a, b) => a - b);
const RESPONSE_CODE_OPTIONS = Object.keys(RESPONSE_CODES)
  .map(Number)
  .sort((a, b) => a - b);

/** The four decision colours a row can carry. */
export type Decision = "block" | "ok" | "cache" | "rewrite";

export function decisionOf(source: QuerySource): Decision {
  if (source === "blocked") return "block";
  if (source === "cache") return "cache";
  if (source === "rewrite") return "rewrite";
  return "ok";
}

/** Line icons, one stroke weight, drawn in currentColor. */
const ICON_PATHS = {
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16.5 16.5L21 21",
  check: "M5 12.5l4.5 4.5L19 7.5",
  x: "M6 6l12 12M18 6L6 18",
  block: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM5.6 5.6l12.8 12.8",
  chev: "M9 6l6 6-6 6",
  swap: "M4 8h14l-3-3M20 16H6l3 3",
  bolt: "M13 3L5 13.5h6L10 21l8-10.5h-6z",
  copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  sliders: "M4 7h10M18 7h2M4 17h4M12 17h8M14 4.5v5M8 14.5v5",
  home: "M4 11l8-6 8 6v8H4z",
  download: "M12 4v11M7 10.5l5 5 5-5M5 20h14",
  trash: "M5 7h14M10 7V5h4v2M7 7l1 13h8l1-13M11 10v7M13 10v7",
  "panel-right": "M3 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM15 3v18",
  "panel-right-close": "M3 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM15 3v18M10 9l-3 3 3 3",
  plus: "M12 5v14M5 12h14",
} as const;

export type IconName = keyof typeof ICON_PATHS;

export function Icon({ name, className }: { name: IconName; className?: string }) {
  return (
    <svg
      className={className ? `${styles.ic} ${className}` : styles.ic}
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <path d={ICON_PATHS[name]} />
    </svg>
  );
}

const MARK_ICON: Record<Decision, IconName> = {
  ok: "check",
  cache: "bolt",
  block: "block",
  rewrite: "swap",
};

/** The decision label for a row: upstream reads "Erlaubt", local "Lokal". */
export function decisionLabel(row: LogRow, t: (key: MessageKey) => string, lang: "de" | "en"): string {
  if (row.source === "upstream") return t("logs.hz.allowed");
  return sourceLabel(row.source, lang);
}

/** Round dot with symbol plus label, coloured by decision. */
export function DecisionMark({ row, large = false }: { row: LogRow; large?: boolean }) {
  const { t, lang } = useI18n();
  const decision = decisionOf(row.source);
  return (
    <span className={styles.mark} data-decision={decision} data-large={large || undefined}>
      <i className={styles.markDot}>
        <Icon name={MARK_ICON[decision]} />
      </i>
      {decisionLabel(row, t, lang)}
    </span>
  );
}

/** A `datetime-local` value is local wall-clock text; turn it into epoch ms, or
 *  `null` when empty or unparseable. */
function toMs(local: string): number | null {
  if (!local) return null;
  const ms = new Date(local).getTime();
  return Number.isNaN(ms) ? null : ms;
}

function keyRows(rows: LogRow[]): { key: string; row: LogRow }[] {
  const seen = new Map<string, number>();
  return rows.map((row) => {
    const base = rowKeyBase(row);
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    return { key: n === 0 ? base : `${base}#${n}`, row };
  });
}

function sameSet(a: QuerySource[], b: QuerySource[]): boolean {
  return a.length === b.length && a.every((value) => b.includes(value));
}

/** Load the cluster roster so a row's origin can read as a server hostname
 *  instead of a node-id prefix. A single-node instance gets just itself, and
 *  then `showNodes` is false so the node column stays hidden. */
function useNodeLabels() {
  const [nodes, setNodes] = useState<NodeInfo[]>([]);
  useEffect(() => {
    const controller = new AbortController();
    api
      .nodes(controller.signal)
      .then((res) => setNodes(res.nodes))
      .catch(() => {
        /* no roster just means the node column stays hidden */
      });
    return () => controller.abort();
  }, []);

  const nodeLabels = useMemo(() => {
    const map = new Map<string, string>();
    for (const node of nodes) map.set(node.id, node.label);
    return map;
  }, [nodes]);
  const selfLabel = useMemo(() => nodes.find((node) => node.self)?.label ?? "", [nodes]);
  const labelFor = useCallback(
    (row: LogRow) =>
      !row.origin ? selfLabel : (nodeLabels.get(row.origin) ?? row.origin.slice(0, 8)),
    [nodeLabels, selfLabel],
  );
  return { labelFor, showNodes: nodes.length > 1 };
}

/** The phishing filter: a pill trigger with a themed popover. Behaves like a
 *  listbox: open on click or arrow key, pick with click or Enter, close on
 *  Escape or an outside click; the active row carries a check. */
function PhishingFilter({
  value,
  onChange,
}: {
  value: PhishingQuery | null;
  onChange: (next: PhishingQuery | null) => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onPointer = (event: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onPointer);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onPointer);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    wrapRef.current?.querySelector<HTMLButtonElement>("[role='option'][data-selected]")?.focus();
  }, [open]);

  const optionLabel = (option: PhishingQuery | null) =>
    option === null
      ? t("logs.phishingOff")
      : option === "any"
        ? t("logs.phishingAny")
        : option === "warn"
          ? t("logs.phishingWarn")
          : t("logs.phishingBlock");

  const moveFocus = (delta: number) => {
    const items = wrapRef.current?.querySelectorAll<HTMLButtonElement>("[role='option']");
    if (!items || items.length === 0) return;
    const list = Array.from(items);
    const current = list.findIndex((el) => el === document.activeElement);
    list[(current + delta + list.length) % list.length]?.focus();
  };

  return (
    <div className={styles.phishingFilter} ref={wrapRef}>
      <button
        type="button"
        className={styles.selectPill}
        data-on={value !== null || undefined}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls="phishing-filter-listbox"
        aria-label={t("logs.filterPhishing")}
        onClick={() => setOpen((prev) => !prev)}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            setOpen(true);
          }
        }}
      >
        <span className={styles.phishDot} data-mode={value ?? "off"} aria-hidden="true" />
        <span className={styles.selectPillLabel}>{optionLabel(value)}</span>
        <Icon name="chev" className={styles.selectCaret} />
      </button>
      {open && (
        <ul
          id="phishing-filter-listbox"
          className={styles.popover}
          role="listbox"
          aria-label={t("logs.filterPhishing")}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown") {
              event.preventDefault();
              moveFocus(1);
            } else if (event.key === "ArrowUp") {
              event.preventDefault();
              moveFocus(-1);
            }
          }}
        >
          {PHISHING_OPTIONS.map((option) => {
            const selected = option === value;
            return (
              <li key={option ?? "off"}>
                <button
                  type="button"
                  role="option"
                  aria-selected={selected}
                  className={styles.popoverOption}
                  data-selected={selected || undefined}
                  onClick={() => {
                    onChange(option);
                    setOpen(false);
                  }}
                >
                  <span className={styles.phishDot} data-mode={option ?? "off"} aria-hidden="true" />
                  <span className={styles.popoverLabel}>{optionLabel(option)}</span>
                  {selected && <Icon name="check" className={styles.popoverCheck} />}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

export function Logs() {
  const { t, lang, locale } = useI18n();
  const { isAdmin, isPrimary } = useAuth();
  // "?q=<domain>" from links elsewhere (e.g. the overview) pre-fills the search.
  const [searchParams] = useSearchParams();
  const paramQ = searchParams.get("q") ?? "";
  const paramList = searchParams.get("list");
  const [input, setInput] = useState(paramQ);
  const [query, setQuery] = useState(paramQ);
  const [live, setLive] = useState(true);
  const [selected, setSelected] = useState<{ key: string; row: LogRow } | null>(null);
  const [detailCollapsed, setDetailCollapsed] = useState(false);
  const [panelOpen, setPanelOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [purgeOpen, setPurgeOpen] = useState(false);
  // Nach einem Loeschlauf einmal hochgezaehlt, damit die Verlaufsansicht neu laedt.
  const [purgeNonce, setPurgeNonce] = useState(0);
  const searchRef = useRef<HTMLInputElement>(null);
  const lastRowRef = useRef<HTMLElement | null>(null);

  // Facet filters. Any one of them switches the page into history mode.
  const [sources, setSources] = useState<QuerySource[]>([]);
  const [transports, setTransports] = useState<QueryTransport[]>([]);
  const [phishing, setPhishing] = useState<PhishingQuery | null>(null);
  const [recordType, setRecordType] = useState<number | null>(null);
  const [responseCode, setResponseCode] = useState<number | null>(null);
  const [resolver, setResolver] = useState<string | null>(null);
  const [device, setDevice] = useState<string | null>(null);
  const [group, setGroup] = useState<string | null>(null);
  const [blockList, setBlockList] = useState<string | null>(paramList);
  const [excludeDomains, setExcludeDomains] = useState<string[]>([]);
  const [excludeInput, setExcludeInput] = useState("");
  const [startStr, setStartStr] = useState("");
  const [endStr, setEndStr] = useState("");
  const [resolverOptions, setResolverOptions] = useState<ResolverStat[]>([]);
  const [deviceOptions, setDeviceOptions] = useState<ClientRow[]>([]);
  const [groupOptions, setGroupOptions] = useState<Group[]>([]);
  const [blockListOptions, setBlockListOptions] = useState<{ key: string; name: string }[]>([]);
  // Country and ASN refine the live feed only (geo runs on the hot ring;
  // durable history has no geo index).
  const [geoCountry, setGeoCountry] = useState("");
  const [geoAsn, setGeoAsn] = useState("");

  useEffect(() => {
    if (!paramQ) return;
    setInput(paramQ);
    setQuery(paramQ);
  }, [paramQ]);

  useEffect(() => {
    if (paramList) setPanelOpen(true);
  }, [paramList]);

  useEffect(() => {
    const id = setTimeout(() => setQuery(input), SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(id);
  }, [input]);

  useEffect(() => {
    const controller = new AbortController();
    api
      .resolverStats(controller.signal)
      .then(setResolverOptions)
      .catch(() => {
        /* a missing resolver list just means an empty select */
      });
    return () => controller.abort();
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    api
      .clients(controller.signal)
      .then((view) => {
        setDeviceOptions(view.clients.filter((row) => row.known && !!row.name));
        setGroupOptions(view.groups);
      })
      .catch(() => {
        /* a missing devices view just means empty selects */
      });
    return () => controller.abort();
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    api
      .lists(controller.signal)
      .then((view) => {
        const opts: { key: string; name: string }[] = [];
        opts.push({ key: "own", name: t("logs.blockListOwn") });
        for (const sub of view.subscriptions) {
          if (sub.kind === "block" || sub.kind === "warn") opts.push({ key: sub.id, name: sub.name });
        }
        for (const pre of view.presets) {
          if (pre.kind === "block") {
            const already = view.subscriptions.some((s) => s.preset === pre.key);
            if (!already) opts.push({ key: pre.key, name: pre.name });
          }
        }
        setBlockListOptions(opts);
      })
      .catch(() => {});
    return () => controller.abort();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const startMs = useMemo(() => toMs(startStr), [startStr]);
  const endMs = useMemo(() => toMs(endStr), [endStr]);

  const geoCountryVal = geoCountry.trim().toUpperCase() || undefined;
  const geoAsnVal = useMemo(() => {
    const raw = geoAsn.trim();
    if (raw === "") return undefined;
    const n = Number(raw);
    return Number.isInteger(n) && n >= 0 ? n : undefined;
  }, [geoAsn]);

  const facetsActive =
    sources.length > 0 ||
    transports.length > 0 ||
    phishing !== null ||
    recordType !== null ||
    responseCode !== null ||
    resolver !== null ||
    device !== null ||
    group !== null ||
    blockList !== null ||
    excludeDomains.length > 0 ||
    startMs !== null ||
    endMs !== null;

  const activeSegment = SEGMENTS.find((segment) => sameSet(segment.sources, sources))?.id ?? null;

  // Keep the active segment visible when the bar scrolls sideways (phone).
  const segRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const bar = segRef.current;
    const on = bar?.querySelector<HTMLElement>("[aria-pressed='true']");
    if (!bar || !on) return;
    const left = on.offsetLeft - bar.offsetLeft;
    if (left < bar.scrollLeft || left + on.offsetWidth > bar.scrollLeft + bar.clientWidth) {
      bar.scrollTo({ left: Math.max(0, left - 12), behavior: "smooth" });
    }
  }, [activeSegment]);

  // Panel-only filters, for the count on the filter button. Geo only counts
  // while it applies (a history facet disables it).
  const panelActiveCount =
    (activeSegment === null ? 1 : 0) +
    (transports.length > 0 ? 1 : 0) +
    (phishing !== null ? 1 : 0) +
    (blockList !== null ? 1 : 0) +
    (excludeDomains.length > 0 ? 1 : 0) +
    (recordType !== null ? 1 : 0) +
    (responseCode !== null ? 1 : 0) +
    (resolver !== null ? 1 : 0) +
    (device !== null || group !== null ? 1 : 0) +
    (startMs !== null || endMs !== null ? 1 : 0) +
    (!facetsActive && (geoCountryVal !== undefined || geoAsnVal !== undefined) ? 1 : 0);

  const historyFilter = useMemo<HistoryFilter>(
    () => ({
      sources,
      transports,
      phishing,
      recordType,
      responseCode,
      resolver,
      device,
      group,
      blockList,
      excludeDomains,
      startMs,
      endMs,
      q: query,
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- purgeNonce erzwingt nur das Neuladen
    [
      sources,
      transports,
      phishing,
      recordType,
      responseCode,
      resolver,
      device,
      group,
      blockList,
      excludeDomains,
      startMs,
      endMs,
      query,
      purgeNonce,
    ],
  );

  // A text search reads the full durable history, unless a geo filter is set
  // (live only), then the search stays live.
  const searching = query.trim().length > 0;
  const geoActive = geoCountryVal !== undefined || geoAsnVal !== undefined;
  const explore = facetsActive || (searching && !geoActive);
  // Filter, die der Download mitnehmen kann (ohne Von/Bis und Geo).
  const exportFiltersActive =
    searching ||
    sources.length > 0 ||
    transports.length > 0 ||
    phishing !== null ||
    blockList !== null ||
    excludeDomains.length > 0 ||
    recordType !== null ||
    responseCode !== null ||
    resolver !== null ||
    device !== null ||
    group !== null;

  // Switching live/history swaps the list, so a selection from the other list goes.
  useEffect(() => {
    setSelected(null);
  }, [explore]);

  // A closed time range cannot grow, so live is off for it.
  const liveLocked = endMs !== null;
  const liveRunning = live && !liveLocked;

  const liveState = useLogs(query, live, !explore, geoCountryVal, geoAsnVal);
  const history = useHistory(historyFilter, explore, liveRunning);

  // The unfiltered ring feeds the per-minute sentence and the segment counts.
  // Reuses the live feed when that already is the unfiltered ring.
  const ringSeparate = explore || searching || geoActive;
  // Background ring for the sentence: slower poll than the visible feed.
  const pulseState = useLogs("", liveRunning, ringSeparate, undefined, undefined, PULSE_REFRESH_MS);
  const ring = ringSeparate ? pulseState.rows : liveState.rows;

  const pulse = useMemo(() => {
    if (!ring) return null;
    const now = Date.now();
    const within = ring.filter((row) => now - row.at_ms <= 60_000).length;
    if (ring.length >= LOG_LIMIT && within === ring.length) {
      // Ring saturated within the minute: extrapolate from its time span.
      const oldest = Math.min(...ring.map((row) => row.at_ms));
      const span = Math.max(now - oldest, 1_000);
      return { n: Math.round((ring.length * 60_000) / span), approx: true };
    }
    return { n: within, approx: false };
  }, [ring]);

  const counts = useMemo(() => {
    const c: Record<Decision | "all", number> = { all: 0, block: 0, ok: 0, cache: 0, rewrite: 0 };
    for (const row of ring ?? []) {
      c.all += 1;
      c[decisionOf(row.source)] += 1;
    }
    return c;
  }, [ring]);

  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const { labelFor, showNodes } = useNodeLabels();

  function toggleTransport(transport: QueryTransport) {
    setTransports((prev) =>
      prev.includes(transport) ? prev.filter((value) => value !== transport) : [...prev, transport],
    );
  }

  function toggleSource(source: QuerySource) {
    setSources((prev) =>
      prev.includes(source) ? prev.filter((value) => value !== source) : [...prev, source],
    );
  }

  function resetFilters() {
    setSources([]);
    setTransports([]);
    setPhishing(null);
    setBlockList(null);
    setExcludeDomains([]);
    setExcludeInput("");
    setRecordType(null);
    setResponseCode(null);
    setResolver(null);
    setDevice(null);
    setGroup(null);
    setStartStr("");
    setEndStr("");
    setGeoCountry("");
    setGeoAsn("");
  }

  function resetAll() {
    resetFilters();
    setInput("");
    setQuery("");
    searchRef.current?.focus();
  }

  const select = useCallback((entry: { key: string; row: LogRow } | null, from?: HTMLElement) => {
    if (from) lastRowRef.current = from;
    setSelected((prev) => (entry && prev?.key === entry.key ? null : entry));
    if (entry) setDetailCollapsed(false);
  }, []);

  const closeDetail = useCallback(() => {
    setSelected(null);
    lastRowRef.current?.focus();
  }, []);

  // Escape closes the detail, "/" jumps to the search.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing =
        target?.tagName === "INPUT" ||
        target?.tagName === "SELECT" ||
        target?.tagName === "TEXTAREA" ||
        !!target?.isContentEditable;
      if (event.key === "Escape" && selected && !document.querySelector('[aria-modal="true"]')) {
        closeDetail();
      } else if (event.key === "/" && !typing) {
        event.preventDefault();
        searchRef.current?.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [selected, closeDetail]);

  const term = query.trim();
  const liveOn = liveRunning;

  let say: ReactNode;
  if (explore) {
    say = liveOn ? t("logs.hz.sayHistoryLive") : t("logs.hz.sayHistory");
  } else if (!live) {
    say = t("logs.hz.sayPaused");
  } else if (!pulse) {
    say = t("logs.hz.sayLiveIdle");
  } else {
    const template = t(pulse.approx ? "logs.hz.sayLiveApprox" : "logs.hz.sayLive");
    const [before, after = ""] = template.split("{n}");
    say = (
      <>
        {before}
        <b className={styles.sayNum}>{nf.format(pulse.n)}</b>
        {after}
      </>
    );
  }

  const results = explore ? (
    <HistoryResults
      state={history}
      animate={liveOn}
      selectedKey={selected?.key ?? null}
      onSelect={select}
      searching={searching}
      term={term}
      onReset={resetAll}
      labelFor={showNodes ? labelFor : null}
    />
  ) : (
    <LiveResults
      state={liveState}
      selectedKey={selected?.key ?? null}
      onSelect={select}
      searching={searching}
      term={term}
      onReset={resetAll}
      labelFor={showNodes ? labelFor : null}
      animate={liveOn}
    />
  );

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div>
          <h1 className={styles.title}>{t("logs.hz.title")}</h1>
          <p className={styles.say} aria-live="polite">
            {say}
          </p>
        </div>
      </header>

      <div className={styles.tools}>
        <label className={styles.search}>
          <Icon name="search" className={styles.searchIcon} />
          <input
            ref={searchRef}
            type="search"
            className={styles.searchInput}
            placeholder={t("logs.hz.searchPlaceholder")}
            aria-label={t("logs.hz.searchLabel")}
            value={input}
            onChange={(event) => setInput(event.target.value)}
            autoComplete="off"
            spellCheck={false}
          />
        </label>

        <div className={styles.seg} ref={segRef} role="group" aria-label={t("logs.hz.segLabel")}>
          {SEGMENTS.map((segment) => {
            const on = activeSegment === segment.id;
            return (
              <button
                key={segment.id}
                type="button"
                aria-pressed={on}
                onClick={() => setSources(segment.sources)}
              >
                {segment.id !== "all" && (
                  <span className={styles.segDot} data-decision={segment.id} aria-hidden="true" />
                )}
                {t(segment.label)}
                {ring ? <span className={styles.segCount}>{nf.format(counts[segment.id])}</span> : null}
              </button>
            );
          })}
        </div>

        <button
          type="button"
          className={styles.filterButton}
          data-on={panelActiveCount > 0 || undefined}
          aria-expanded={panelOpen}
          aria-controls="log-filter-panel"
          onClick={() => setPanelOpen((value) => !value)}
        >
          <Icon name="sliders" />
          {t("logs.filters")}
          {panelActiveCount > 0 ? <span className={styles.filterCount}>{panelActiveCount}</span> : null}
        </button>

        <button
          type="button"
          className={styles.filterButton}
          aria-haspopup="dialog"
          onClick={() => setExportOpen(true)}
        >
          <Icon name="download" />
          {t("logs.export.button")}
        </button>

        {isAdmin && isPrimary && (
          <button
            type="button"
            className={styles.filterButton}
            aria-haspopup="dialog"
            onClick={() => setPurgeOpen(true)}
          >
            <Icon name="trash" />
            {t("logs.purge.button")}
          </button>
        )}

        {(facetsActive || geoActive) && (
          <button type="button" className={styles.textButton} onClick={resetFilters}>
            {t("logs.filterReset")}
          </button>
        )}

        <button
          type="button"
          className={styles.filterButton}
          onClick={() => setDetailCollapsed((v) => !v)}
          aria-label={detailCollapsed ? t("logs.hz.showDetail") : t("logs.hz.hideDetail")}
          title={detailCollapsed ? t("logs.hz.showDetail") : t("logs.hz.hideDetail")}
        >
          <Icon name={detailCollapsed ? "panel-right" : "panel-right-close"} />
        </button>

        <label className={styles.liveSwitch} title={liveLocked ? t("logs.hz.liveRangeHint") : undefined}>
          <span className={styles.liveLabel} data-on={liveOn || undefined}>
            <span className={styles.liveDot} aria-hidden="true" />
            {t("logs.live")}
          </span>
          <Toggle
            checked={liveOn}
            onChange={setLive}
            label={t("logs.liveToggle")}
            disabled={liveLocked}
          />
        </label>
      </div>

      <LogExport
        open={exportOpen}
        onClose={() => setExportOpen(false)}
        filter={exportFiltersActive ? historyFilter : null}
      />

      <LogPurge
        open={purgeOpen}
        onClose={() => setPurgeOpen(false)}
        onPurged={() => setPurgeNonce((value) => value + 1)}
      />

      {panelOpen && (
        <section id="log-filter-panel" className={styles.panel} aria-label={t("logs.filters")}>
          <p className={styles.panelNote}>{t("logs.hz.scopeNote")}</p>
          <div className={styles.panelGrid}>
            <div className={styles.field} role="group" aria-labelledby="log-filter-source">
              <span className={styles.fieldLabel} id="log-filter-source">
                {t("logDetail.source")}
              </span>
              <div className={styles.chips}>
                {SOURCE_FACETS.map((source) => {
                  const on = sources.includes(source);
                  return (
                    <button
                      key={source}
                      type="button"
                      className={styles.chip}
                      aria-pressed={on}
                      onClick={() => toggleSource(source)}
                    >
                      <span
                        className={styles.segDot}
                        data-decision={decisionOf(source)}
                        aria-hidden="true"
                      />
                      {sourceLabel(source, lang)}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className={styles.field} role="group" aria-labelledby="log-filter-transport">
              <span className={styles.fieldLabel} id="log-filter-transport">
                {t("logs.transport")}
              </span>
              <div className={styles.chips}>
                {TRANSPORT_FACETS.map((transport) => {
                  const on = transports.includes(transport);
                  return (
                    <button
                      key={transport}
                      type="button"
                      className={styles.chip}
                      aria-pressed={on}
                      onClick={() => toggleTransport(transport)}
                    >
                      {transportLabel(transport, lang)}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterPhishing")}</span>
              <PhishingFilter value={phishing} onChange={setPhishing} />
            </div>

            {blockListOptions.length > 0 && (
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("logs.filterBlockList")}</span>
                <select
                  className={styles.input}
                  value={blockList ?? ""}
                  onChange={(event) =>
                    setBlockList(event.target.value === "" ? null : event.target.value)
                  }
                >
                  <option value="">{t("logs.filterAny")}</option>
                  {blockListOptions.map((opt) => (
                    <option key={opt.key} value={opt.key}>
                      {opt.name}
                    </option>
                  ))}
                </select>
              </label>
            )}

            <div className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterExclude")}</span>
              <div className={styles.tagInput}>
                {excludeDomains.map((domain) => (
                  <span key={domain} className={styles.tag}>
                    {domain}
                    <button
                      type="button"
                      className={styles.tagRemove}
                      aria-label={`${domain} ${t("logs.filterExcludeRemove")}`}
                      onClick={() => setExcludeDomains((prev) => prev.filter((d) => d !== domain))}
                    >
                      <Icon name="x" />
                    </button>
                  </span>
                ))}
                <input
                  type="text"
                  className={styles.tagField}
                  placeholder={excludeDomains.length === 0 ? t("logs.filterExcludePlaceholder") : ""}
                  value={excludeInput}
                  onChange={(event) => setExcludeInput(event.target.value)}
                  onKeyDown={(event) => {
                    const value = excludeInput.trim().toLowerCase();
                    if ((event.key === "Enter" || event.key === ",") && value) {
                      event.preventDefault();
                      if (!excludeDomains.includes(value)) {
                        setExcludeDomains((prev) => [...prev, value]);
                      }
                      setExcludeInput("");
                    }
                    if (event.key === "Backspace" && !excludeInput && excludeDomains.length > 0) {
                      setExcludeDomains((prev) => prev.slice(0, -1));
                    }
                  }}
                  onBlur={() => {
                    const value = excludeInput.trim().toLowerCase();
                    if (value && !excludeDomains.includes(value)) {
                      setExcludeDomains((prev) => [...prev, value]);
                    }
                    setExcludeInput("");
                  }}
                />
              </div>
              <span className={styles.fieldHint}>{t("logs.filterExcludeHint")}</span>
            </div>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterType")}</span>
              <select
                className={styles.input}
                value={recordType ?? ""}
                onChange={(event) =>
                  setRecordType(event.target.value === "" ? null : Number(event.target.value))
                }
              >
                <option value="">{t("logs.filterAny")}</option>
                {RECORD_TYPE_OPTIONS.map((code) => (
                  <option key={code} value={code}>
                    {recordTypeLabel(code)}
                  </option>
                ))}
              </select>
            </label>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterCode")}</span>
              <select
                className={styles.input}
                value={responseCode ?? ""}
                onChange={(event) =>
                  setResponseCode(event.target.value === "" ? null : Number(event.target.value))
                }
              >
                <option value="">{t("logs.filterAny")}</option>
                {RESPONSE_CODE_OPTIONS.map((code) => (
                  <option key={code} value={code}>
                    {responseCodeLabel(code)}
                  </option>
                ))}
              </select>
            </label>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterResolver")}</span>
              <select
                className={styles.input}
                value={resolver ?? ""}
                onChange={(event) => setResolver(event.target.value === "" ? null : event.target.value)}
                disabled={resolverOptions.length === 0}
              >
                <option value="">{t("logs.filterAny")}</option>
                {resolverOptions.map((option) => (
                  <option key={option.resolver} value={option.resolver}>
                    {resolverLabel(option.resolver)}
                  </option>
                ))}
              </select>
            </label>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterDeviceGroup")}</span>
              <select
                className={styles.input}
                value={device != null ? `d:${device}` : group != null ? `g:${group}` : ""}
                onChange={(event) => {
                  const value = event.target.value;
                  if (value.startsWith("g:")) {
                    setGroup(value.slice(2));
                    setDevice(null);
                  } else if (value.startsWith("d:")) {
                    setDevice(value.slice(2));
                    setGroup(null);
                  } else {
                    setDevice(null);
                    setGroup(null);
                  }
                }}
                disabled={deviceOptions.length === 0 && groupOptions.length === 0}
              >
                <option value="">{t("logs.filterAny")}</option>
                {groupOptions.length > 0 && (
                  <optgroup label={t("logs.filterGroups")}>
                    {groupOptions.map((option) => (
                      <option key={option.id} value={`g:${option.id}`}>
                        {option.name}
                      </option>
                    ))}
                  </optgroup>
                )}
                {deviceOptions.length > 0 && (
                  <optgroup label={t("logs.filterDevices")}>
                    {deviceOptions.map((option) => (
                      <option key={option.target} value={`d:${option.target}`}>
                        {option.name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
            </label>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterFrom")}</span>
              <input
                type="datetime-local"
                className={styles.input}
                value={startStr}
                onChange={(event) => setStartStr(event.target.value)}
              />
            </label>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("logs.filterTo")}</span>
              <input
                type="datetime-local"
                className={styles.input}
                value={endStr}
                onChange={(event) => setEndStr(event.target.value)}
              />
            </label>

            <fieldset className={styles.geoField} disabled={facetsActive}>
              <legend className={styles.fieldLabel}>{t("logs.filterGeo")}</legend>
              <div className={styles.geoInputs}>
                <input
                  type="text"
                  className={styles.input}
                  value={geoCountry}
                  onChange={(event) => setGeoCountry(event.target.value)}
                  placeholder={t("logs.filterGeoCountry")}
                  aria-label={t("logs.filterGeoCountry")}
                  maxLength={2}
                  autoComplete="off"
                  spellCheck={false}
                />
                <input
                  type="number"
                  className={styles.input}
                  value={geoAsn}
                  onChange={(event) => setGeoAsn(event.target.value)}
                  placeholder={t("logs.filterGeoAsn")}
                  aria-label={t("logs.filterGeoAsn")}
                  min={0}
                  step={1}
                  autoComplete="off"
                />
              </div>
              <span className={styles.fieldHint}>
                {facetsActive ? t("logs.hz.geoLiveOnly") : t("logs.filterGeoHint")}
              </span>
            </fieldset>
          </div>
        </section>
      )}

      <div className={styles.logwrap} data-open={selected ? true : undefined} data-collapsed={detailCollapsed || undefined}>
        <section className={styles.results} aria-label={t("logs.hz.tableLabel")}>
          {results}
        </section>

        {selected ? (
          <div className={styles.scrim} onClick={closeDetail} aria-hidden="true" />
        ) : null}
        <aside
          className={styles.detail}
          data-open={selected ? true : undefined}
          aria-label={t("logs.hz.detailLabel")}
        >
          {selected ? (
            <LogDetail
              key={selected.key}
              row={selected.row}
              nodeLabel={labelFor(selected.row)}
              showNode={showNodes}
              onClose={closeDetail}
            />
          ) : (
            <div className={styles.detailHint}>
              <svg viewBox="0 0 44 44" aria-hidden="true">
                <circle cx="8" cy="22" r="3" />
                <circle cx="22" cy="22" r="3" />
                <circle cx="36" cy="22" r="3" />
                <path d="M11 22h8M25 22h8" />
              </svg>
              <p>
                {t("logs.hz.hintTitle")}
                <br />
                {t("logs.hz.hintText")}
              </p>
            </div>
          )}
        </aside>
      </div>
    </div>
  );
}

type SelectFn = (entry: { key: string; row: LogRow } | null, from?: HTMLElement) => void;

interface ResultsProps {
  selectedKey: string | null;
  onSelect: SelectFn;
  searching: boolean;
  term: string;
  onReset: () => void;
  labelFor: ((row: LogRow) => string) | null;
}

/** Friendly empty and error states: a line drawing, a title, one sentence, one action. */
function EmptyState({
  title,
  text,
  action,
  tone,
}: {
  title: string;
  text: string;
  action?: ReactNode;
  tone?: "error";
}) {
  return (
    <div className={styles.empty} data-tone={tone}>
      <svg className={styles.emptyArt} viewBox="0 0 120 60" aria-hidden="true">
        <path d="M2 44c14-2 20-18 34-18s16 12 28 12 14-22 28-22 16 14 26 16" />
        <path d="M2 54h116" strokeDasharray="2 5" />
      </svg>
      <h3 className={styles.emptyTitle}>{title}</h3>
      <p className={styles.emptyText}>{text}</p>
      {action}
    </div>
  );
}

function Skeleton() {
  return (
    <div className={styles.card} aria-busy="true">
      <TableHead labelFor={null} />
      {Array.from({ length: 9 }, (_, i) => (
        <div key={i} className={styles.skel} style={{ animationDelay: `${i * 40}ms` }}>
          <i />
          <i />
          <i />
          <i />
        </div>
      ))}
    </div>
  );
}

function TableHead({ labelFor }: { labelFor: ResultsProps["labelFor"] }) {
  const { t } = useI18n();
  return (
    <div className={styles.thead} data-nodes={labelFor ? true : undefined} aria-hidden="true">
      <span>{t("logs.colTime")}</span>
      <span>{t("logs.hz.colDevice")}</span>
      <span>{t("logs.colDomain")}</span>
      <span>{t("logDetail.type")}</span>
      <span>{t("logs.hz.colDecision")}</span>
      {labelFor ? <span>{t("logs.nodeBadge")}</span> : null}
      <span className={styles.alignEnd}>{t("logDetail.duration")}</span>
    </div>
  );
}

/** The ring-backed live view: the newest entries, polled while live is on. */
function LiveResults({
  state,
  animate,
  ...props
}: ResultsProps & { state: ReturnType<typeof useLogs>; animate: boolean }) {
  const { t } = useI18n();
  const { rows, error, loading } = state;

  if (rows === null) {
    if (error) {
      return (
        <div className={styles.card}>
          <EmptyState
            tone="error"
            title={t("logs.hz.errorTitle")}
            text={t("logs.unreachable", { error })}
          />
        </div>
      );
    }
    return loading ? <Skeleton /> : <div className={styles.card}><EmptyState title={t("logs.hz.emptyTitle")} text={t("logs.hz.emptyText")} /></div>;
  }
  if (rows.length === 0) {
    return (
      <div className={styles.card}>
        {props.searching ? (
          <EmptyState
            title={t("logs.hz.noMatchTitle", { term: props.term })}
            text={t("logs.hz.noMatchText")}
            action={
              <button type="button" className={styles.btnGhost} onClick={props.onReset}>
                {t("logs.filterReset")}
              </button>
            }
          />
        ) : (
          <EmptyState
            title={t("logs.hz.emptyTitle")}
            text={t("logs.hz.emptyText")}
            action={
              <Link className={styles.btnGhost} to="/geraete">
                {t("logs.hz.emptyAction")}
              </Link>
            }
          />
        )}
      </div>
    );
  }
  return (
    <>
      <p className={styles.caption}>
        {props.searching
          ? rows.length === LOG_LIMIT
            ? t("logs.matchesPlus", { n: rows.length })
            : t("logs.matches", { n: rows.length })
          : t("logs.recent", { n: rows.length })}
        {error ? <span className={styles.captionWarn}>{t("logs.hz.updatesInterrupted")}</span> : null}
      </p>
      <div className={styles.card}>
        <LogTable rows={rows} animate={animate} {...props} />
      </div>
    </>
  );
}

/** The DuckDB-backed history view: filtered results with "load older" paging. */
function HistoryResults({
  state,
  ...props
}: ResultsProps & { state: ReturnType<typeof useHistory>; animate: boolean }) {
  const { t } = useI18n();
  const { rows, error, loading, loadingMore, hasMore, loadMore } = state;

  if (rows === null) {
    if (error) {
      return (
        <div className={styles.card}>
          <EmptyState
            tone="error"
            title={t("logs.hz.errorTitle")}
            text={t("logs.historyError", { error })}
          />
        </div>
      );
    }
    return <Skeleton />;
  }
  if (rows.length === 0) {
    return (
      <div className={styles.card}>
        {error ? (
          <EmptyState tone="error" title={t("logs.hz.errorTitle")} text={t("logs.historyError", { error })} />
        ) : (
          <EmptyState
            title={
              props.searching ? t("logs.hz.noMatchTitle", { term: props.term }) : t("logs.hz.noFilterMatchTitle")
            }
            text={t("logs.hz.noMatchText")}
            action={
              <button type="button" className={styles.btnGhost} onClick={props.onReset}>
                {t("logs.filterReset")}
              </button>
            }
          />
        )}
      </div>
    );
  }
  return (
    <>
      <p className={styles.caption}>
        {t("logs.historyShown", { n: rows.length })}
        {error ? <span className={styles.captionWarn}>{t("logs.historyError", { error })}</span> : null}
      </p>
      <div className={styles.card} aria-busy={loading || undefined} data-busy={loading || undefined}>
        <LogTable rows={rows} showDate {...props} />
        <div className={styles.more}>
          {hasMore ? (
            <button
              type="button"
              className={styles.btnGhostSm}
              data-busy={loadingMore || undefined}
              onClick={loadMore}
              disabled={loadingMore || loading}
            >
              {loadingMore ? t("logs.loadingOlder") : t("logs.loadOlder")}
            </button>
          ) : (
            <p className={styles.endNote}>{t("logs.historyEnd")}</p>
          )}
        </div>
      </div>
    </>
  );
}

/** Phishing, warning, watched and response-code tags beside a domain. Only the
 *  tags a row actually has show up, so an ordinary row stays quiet. */
function RowTags({ row }: { row: LogRow }) {
  const { t } = useI18n();
  const tags: ReactNode[] = [];
  if (row.phishing) {
    const kindLabel =
      row.phishing.kind === "lookalike"
        ? t("phishing.kindLookalike")
        : row.phishing.kind === "punycode"
          ? t("phishing.kindPunycode")
          : t("phishing.kindNrd");
    const verdict = row.phishing.blocked ? t("phishing.badgeBlock") : t("phishing.badgeWarn");
    const detail = row.phishing.brand ? `${kindLabel} · ${row.phishing.brand}` : kindLabel;
    tags.push(
      <span
        key="phish"
        className={styles.tag}
        data-tone={row.phishing.blocked ? "danger" : "warn"}
        title={`${t("phishing.title")}: ${detail} · ${verdict}`}
      >
        {t("phishing.badge")}
      </span>,
    );
  } else if (row.reason && row.reason !== "blocklist") {
    tags.push(
      <span
        key="reason"
        className={styles.tag}
        data-tone={row.reason === "warning" ? "warn" : "danger"}
        title={t(REASON_KEY[row.reason])}
      >
        {t(REASON_KEY[row.reason])}
      </span>,
    );
  }
  if (row.transport && row.transport !== "plain") {
    tags.push(
      <span
        key="transport"
        className={styles.tag}
        data-tone="info"
        title={t(`transportHint.${row.transport}` as MessageKey)}
      >
        {transportLabel(row.transport)}
      </span>,
    );
  }
  if (row.resolver === RECURSIVE_RESOLVER) {
    tags.push(
      <span key="recursive" className={styles.tag} title={t("logs.recursiveHint")}>
        {t("logs.recursiveBadge")}
      </span>,
    );
  }
  if (row.watched) {
    tags.push(
      <span key="watch" className={styles.tag} data-tone="warn" title={t("logs.watchedHint")}>
        {t("logs.watchedBadge")}
      </span>,
    );
  }
  if (row.rcodeTone !== "none") {
    tags.push(
      <span
        key="rcode"
        className={styles.tag}
        data-tone={row.rcodeTone === "danger" ? "danger" : undefined}
        title={row.rcodeDesc}
      >
        {row.rcode}
      </span>,
    );
  }
  return tags.length > 0 ? <>{tags}</> : null;
}

/** The table: one button row per entry. New live rows slide in; a new block
 *  draws its strike once. Mobile turns each row into a two-line card. */
function LogTable({
  rows,
  selectedKey,
  onSelect,
  labelFor,
  showDate = false,
  animate,
}: ResultsProps & { rows: LogRow[]; showDate?: boolean; animate: boolean }) {
  const { t } = useI18n();
  const keyed = useMemo(() => keyRows(rows), [rows]);

  // Keys already shown, so only rows that arrived with this poll animate.
  const seenRef = useRef<Set<string> | null>(null);
  const fresh = useMemo(() => {
    const seen = seenRef.current;
    if (!seen || !animate) return new Set<string>();
    return new Set(keyed.filter((entry) => !seen.has(entry.key)).map((entry) => entry.key));
  }, [keyed, animate]);
  useEffect(() => {
    seenRef.current = new Set(keyed.map((entry) => entry.key));
  }, [keyed]);

  return (
    <>
      <TableHead labelFor={labelFor} />
      <div className={styles.rows}>
        {keyed.map(({ key, row }) => {
          const on = key === selectedKey;
          const deviceText = row.deviceName ?? row.ptrName ?? row.client;
          const duration = row.durationMs === 0 ? t("logs.hz.instant") : `${row.durationMs} ms`;
          const nodeLabel = labelFor ? labelFor(row) : "";
          return (
            <button
              key={key}
              type="button"
              className={styles.row}
              data-decision={decisionOf(row.source)}
              data-new={fresh.has(key) || undefined}
              data-nodes={labelFor ? true : undefined}
              aria-expanded={on}
              onClick={(event) => onSelect({ key, row }, event.currentTarget)}
            >
              <span className={styles.cTime}>
                {showDate && <span className={styles.cDate}>{row.date}</span>}
                {row.time}
                <span className={styles.cTimeDev}> · {deviceText}</span>
              </span>
              <span className={styles.cDev} title={row.deviceName || row.ptrName ? row.client : undefined}>
                {deviceText}
              </span>
              <span className={styles.cDom}>
                <span className={styles.domain} data-struck={row.isBlocked || undefined} title={row.name}>
                  {row.name}
                </span>
                <RowTags row={row} />
              </span>
              <span className={styles.cType}>{row.type}</span>
              <span className={styles.cDecision}>
                <DecisionMark row={row} />
              </span>
              {labelFor ? (
                <span className={styles.cNode} data-self={!row.origin || undefined} title={nodeLabel}>
                  {nodeLabel}
                </span>
              ) : null}
              <span className={styles.cMs}>{duration}</span>
            </button>
          );
        })}
      </div>
    </>
  );
}
