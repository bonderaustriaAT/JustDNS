import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  api,
  type ClockSlot,
  type ListHit,
  type RangeStats,
  type ReasonCountEntry,
  type Subscription,
  type TypeCountEntry,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Stats.module.css";

function formatMedian(ms: number): string {
  if (ms === 0) return "< 1 ms";
  if (ms >= 10) return `${ms.toFixed(0)} ms`;
  if (ms >= 1) return `${ms.toFixed(1)} ms`;
  if (ms >= 0.1) return `${ms.toFixed(2)} ms`;
  return `${ms.toFixed(3)} ms`;
}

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

const DONUT_COLORS = [
  "var(--signal)",
  "var(--rewrite)",
  "var(--s-cache)",
  "#6c8ebf",
  "#9673a6",
  "#d6a756",
  "#78b0a0",
  "#c97070",
];

type TimeWindow = "24h" | "7d" | "14d" | "30d" | "custom";

const WINDOW_MS: Record<Exclude<TimeWindow, "custom">, number> = {
  "24h": 86_400_000,
  "7d": 7 * 86_400_000,
  "14d": 14 * 86_400_000,
  "30d": 30 * 86_400_000,
};

const DAY_MS = 86_400_000;

function typeName(code: number): string {
  return TYPE_NAMES[code] ?? `TYPE${code}`;
}

function DonutChart({
  data,
  size = 180,
}: {
  data: { label: string; value: number; color: string }[];
  size?: number;
}) {
  const total = data.reduce((s, d) => s + d.value, 0);
  if (total === 0) return null;
  const cx = size / 2;
  const cy = size / 2;
  const r = size * 0.37;
  const sw = size * 0.17;
  const totalPct = data.reduce((s, d) => s + d.value, 0);
  const [hover, setHover] = useState<number | null>(null);

  let cum = 0;
  const arcs = data.map((d, i) => {
    const frac = d.value / totalPct;
    const gap = 0.006;
    const a0 = cum * Math.PI * 2 - Math.PI / 2 + gap;
    cum += frac;
    const a1 = cum * Math.PI * 2 - Math.PI / 2 - gap;
    if (a1 <= a0) return null;
    const large = frac > 0.5 ? 1 : 0;
    const x1 = cx + r * Math.cos(a0);
    const y1 = cy + r * Math.sin(a0);
    const x2 = cx + r * Math.cos(a1);
    const y2 = cy + r * Math.sin(a1);
    return (
      <path
        key={i}
        d={`M${x1.toFixed(2)},${y1.toFixed(2)} A${r},${r} 0 ${large} 1 ${x2.toFixed(2)},${y2.toFixed(2)}`}
        fill="none"
        stroke={d.color}
        strokeWidth={sw}
        style={{
          cursor: "pointer",
          transition: "opacity 0.15s",
          opacity: hover != null && hover !== i ? 0.3 : 1,
        }}
        onMouseEnter={() => setHover(i)}
        onMouseLeave={() => setHover(null)}
      />
    );
  });

  return (
    <div className={styles.donutWrap}>
      <div className={styles.donutSvg}>
        <svg viewBox={`0 0 ${size} ${size}`} width={size} height={size}>
          {arcs}
        </svg>
        {hover != null && data[hover] && (
          <div className={styles.donutCenter}>
            <div className={styles.dcName}>{data[hover].label}</div>
            <div className={styles.dcVal}>
              {((data[hover].value / total) * 100).toFixed(1)}%
            </div>
          </div>
        )}
      </div>
      <div className={styles.donutLegend}>
        {data.map((d, i) => (
          <div
            key={i}
            className={styles.legItem}
            onMouseEnter={() => setHover(i)}
            onMouseLeave={() => setHover(null)}
          >
            <span className={styles.legDot} style={{ background: d.color }} />
            <span className={styles.legName}>{d.label}</span>
            <span className={styles.legPct}>
              {((d.value / total) * 100).toFixed(1)} %
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

function AreaChart({
  slots,
  locale,
}: {
  slots: ClockSlot[];
  locale: string;
}) {
  const ref = useRef<SVGSVGElement>(null);
  const [tooltip, setTooltip] = useState<{
    x: number;
    y: number;
    slot: ClockSlot;
  } | null>(null);
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const tf = useMemo(
    () =>
      new Intl.DateTimeFormat(locale, {
        hour: "2-digit",
        minute: "2-digit",
        day: "2-digit",
        month: "2-digit",
      }),
    [locale],
  );

  if (slots.length === 0) return null;

  const W = 800;
  const H = 200;
  const PAD_L = 50;
  const PAD_R = 10;
  const PAD_T = 10;
  const PAD_B = 30;
  const plotW = W - PAD_L - PAD_R;
  const plotH = H - PAD_T - PAD_B;

  const max = Math.max(1, ...slots.map((s) => s.total));
  const xStep = plotW / Math.max(1, slots.length - 1);

  const totalPoints = slots
    .map((s, i) => `${PAD_L + i * xStep},${PAD_T + plotH - (s.total / max) * plotH}`)
    .join(" ");
  const blockedPoints = slots
    .map((s, i) => `${PAD_L + i * xStep},${PAD_T + plotH - (s.blocked / max) * plotH}`)
    .join(" ");

  const totalArea =
    `${PAD_L},${PAD_T + plotH} ` + totalPoints + ` ${PAD_L + (slots.length - 1) * xStep},${PAD_T + plotH}`;
  const blockedArea =
    `${PAD_L},${PAD_T + plotH} ` + blockedPoints + ` ${PAD_L + (slots.length - 1) * xStep},${PAD_T + plotH}`;

  const yTicks = 5;
  const yLines = Array.from({ length: yTicks + 1 }, (_, i) => {
    const val = (max / yTicks) * i;
    const y = PAD_T + plotH - (i / yTicks) * plotH;
    return { val, y };
  });

  const xLabelEvery = Math.max(1, Math.floor(slots.length / 6));

  const handleMouseMove = useCallback(
    (e: React.MouseEvent<SVGSVGElement>) => {
      const svg = ref.current;
      if (!svg) return;
      const rect = svg.getBoundingClientRect();
      const mx = ((e.clientX - rect.left) / rect.width) * W;
      const idx = Math.round((mx - PAD_L) / xStep);
      if (idx >= 0 && idx < slots.length) {
        setTooltip({
          x: PAD_L + idx * xStep,
          y: PAD_T + plotH - (slots[idx].total / max) * plotH,
          slot: slots[idx],
        });
      }
    },
    [slots, max, xStep],
  );

  return (
    <div className={styles.areaWrap}>
      <div className={styles.areaLegend}>
        <span className={styles.legendItem}>
          <span className={styles.legendDot} style={{ background: "var(--signal)" }} />
          Anfragen
        </span>
        <span className={styles.legendItem}>
          <span className={styles.legendDot} style={{ background: "var(--s-block)" }} />
          Geblockt
        </span>
      </div>
      <svg
        ref={ref}
        viewBox={`0 0 ${W} ${H}`}
        className={styles.areaSvg}
        onMouseMove={handleMouseMove}
        onMouseLeave={() => setTooltip(null)}
      >
        <defs>
          <linearGradient id="areaGradTotal" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--signal)" stopOpacity="0.4" />
            <stop offset="100%" stopColor="var(--signal)" stopOpacity="0.02" />
          </linearGradient>
          <linearGradient id="areaGradBlocked" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--s-block)" stopOpacity="0.4" />
            <stop offset="100%" stopColor="var(--s-block)" stopOpacity="0.02" />
          </linearGradient>
        </defs>

        {yLines.map((yl, i) => (
          <g key={i}>
            <line
              x1={PAD_L}
              y1={yl.y}
              x2={W - PAD_R}
              y2={yl.y}
              stroke="var(--line)"
              strokeWidth="0.5"
            />
            <text
              x={PAD_L - 6}
              y={yl.y + 3}
              textAnchor="end"
              fill="var(--text-faint)"
              fontSize="10"
            >
              {yl.val >= 1000 ? `${(yl.val / 1000).toFixed(0)}k` : Math.round(yl.val)}
            </text>
          </g>
        ))}

        {slots.map((s, i) =>
          i % xLabelEvery === 0 ? (
            <text
              key={i}
              x={PAD_L + i * xStep}
              y={H - 4}
              textAnchor="middle"
              fill="var(--text-faint)"
              fontSize="9"
            >
              {tf.format(new Date(s.slotMs))}
            </text>
          ) : null,
        )}

        <polygon points={totalArea} fill="url(#areaGradTotal)" />
        <polyline points={totalPoints} fill="none" stroke="var(--signal)" strokeWidth="1.5" />

        <polygon points={blockedArea} fill="url(#areaGradBlocked)" />
        <polyline points={blockedPoints} fill="none" stroke="var(--s-block)" strokeWidth="1.5" />

        {tooltip && (
          <>
            <line
              x1={tooltip.x}
              y1={PAD_T}
              x2={tooltip.x}
              y2={PAD_T + plotH}
              stroke="var(--text-muted)"
              strokeWidth="0.5"
              strokeDasharray="3 3"
            />
            <circle cx={tooltip.x} cy={tooltip.y} r={3.5} fill="var(--signal)" />
          </>
        )}
      </svg>
      {tooltip && (
        <div className={styles.chartTooltip}>
          <span className={styles.ttDate}>{tf.format(new Date(tooltip.slot.slotMs))}</span>
          <span className={styles.ttLine}>
            <span className={styles.ttDot} style={{ background: "var(--signal)" }} />
            {nf.format(tooltip.slot.total)}
          </span>
          <span className={styles.ttLine}>
            <span className={styles.ttDot} style={{ background: "var(--s-block)" }} />
            {nf.format(tooltip.slot.blocked)}
          </span>
        </div>
      )}
    </div>
  );
}

let sparkUid = 0;
function Sparkline({ values, color = "var(--signal)" }: { values: number[]; color?: string }) {
  if (values.length < 2) return null;
  const max = Math.max(1, ...values);
  const min = Math.min(...values);
  const range = max - min || 1;
  const w = 200;
  const h = 28;
  const id = useMemo(() => `sp${++sparkUid}`, []);
  const pts = values
    .map((v, i) => {
      const x = (i / (values.length - 1)) * w;
      const y = h - ((v - min) / range) * (h * 0.78) - h * 0.11;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  const last = values[values.length - 1];
  const lastX = w;
  const lastY = h - ((last - min) / range) * (h * 0.78) - h * 0.11;
  return (
    <svg viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" className={styles.sparkline}>
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.25" />
          <stop offset="100%" stopColor={color} stopOpacity="0" />
        </linearGradient>
      </defs>
      <polygon points={`${pts} ${w},${h} 0,${h}`} fill={`url(#${id})`} />
      <polyline points={pts} fill="none" stroke={color} strokeWidth="1.5" strokeLinejoin="round" />
      <circle cx={lastX.toFixed(1)} cy={lastY.toFixed(1)} r="2.5" fill={color} />
    </svg>
  );
}

async function fetchRangeAggregated(
  from: number,
  to: number,
  node: string,
  signal: AbortSignal,
): Promise<{
  range: RangeStats;
  types: TypeCountEntry[];
  reasons: ReasonCountEntry[];
}> {
  const days: { from: number; to: number }[] = [];
  let cursor = from;
  while (cursor < to) {
    const end = Math.min(cursor + DAY_MS, to);
    days.push({ from: cursor, to: end });
    cursor = end;
  }

  const results = await Promise.all(
    days.map(async (d) => {
      const [r, qt, br] = await Promise.all([
        api.statsRange(d.from, d.to, node, signal),
        api.queryTypes(d.from, d.to, node, signal),
        api.blockReasons(d.from, d.to, node, signal),
      ]);
      return { range: r, types: qt, reasons: br };
    }),
  );

  const merged: RangeStats = {
    nodeScope: results[0]?.range.nodeScope ?? "all",
    fromMs: from,
    toMs: to,
    total: 0,
    blocked: 0,
    cached: 0,
    upstream: 0,
    medianMs: null,
    activeClients: 0,
    topClients: [],
    topBlocked: [],
  };

  const typeMap = new Map<number, number>();
  const reasonMap = new Map<string, number>();
  const clientMap = new Map<string, { name?: string; count: number; blocked: number }>();
  const blockedMap = new Map<string, number>();

  for (const r of results) {
    merged.total += r.range.total;
    merged.blocked += r.range.blocked;
    merged.cached += r.range.cached;
    merged.upstream += r.range.upstream;

    for (const t of r.types) {
      typeMap.set(t.type, (typeMap.get(t.type) ?? 0) + t.count);
    }
    for (const b of r.reasons) {
      reasonMap.set(b.reason, (reasonMap.get(b.reason) ?? 0) + b.count);
    }
    for (const c of r.range.topClients) {
      const existing = clientMap.get(c.client);
      if (existing) {
        existing.count += c.count;
        existing.blocked += c.blocked;
      } else {
        clientMap.set(c.client, { name: c.name, count: c.count, blocked: c.blocked });
      }
    }
    for (const b of r.range.topBlocked) {
      blockedMap.set(b.name, (blockedMap.get(b.name) ?? 0) + b.count);
    }
  }

  const medians = results.filter((r) => r.range.medianMs != null).map((r) => r.range.medianMs!);
  if (medians.length > 0) {
    merged.medianMs = medians.reduce((a, b) => a + b, 0) / medians.length;
  }

  const clientSet = new Set<string>();
  for (const r of results) {
    for (const c of r.range.topClients) clientSet.add(c.client);
  }
  merged.activeClients = clientSet.size;

  merged.topClients = [...clientMap.entries()]
    .map(([client, v]) => ({ client, ...v }))
    .sort((a, b) => b.count - a.count)
    .slice(0, 5);
  merged.topBlocked = [...blockedMap.entries()]
    .map(([name, count]) => ({ name, count }))
    .sort((a, b) => b.count - a.count)
    .slice(0, 5);

  const types = [...typeMap.entries()]
    .map(([type, count]) => ({ type, count }))
    .sort((a, b) => b.count - a.count);
  const reasons = [...reasonMap.entries()]
    .map(([reason, count]) => ({ reason, count }))
    .sort((a, b) => b.count - a.count);

  return { range: merged, types, reasons };
}

export function Stats() {
  const { t, locale } = useI18n();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);

  const [range, setRange] = useState<RangeStats | null>(null);
  const [types, setTypes] = useState<TypeCountEntry[]>([]);
  const [reasons, setReasons] = useState<ReasonCountEntry[]>([]);
  const [listHits, setListHits] = useState<ListHit[]>([]);
  const [subs, setSubs] = useState<Subscription[]>([]);
  const [clock, setClock] = useState<ClockSlot[]>([]);
  const [loading, setLoading] = useState(true);
  const [window, setWindow] = useState<TimeWindow>("24h");
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");

  const fetchData = useCallback(
    (win: TimeWindow, cFrom?: string, cTo?: string) => {
      const ctrl = new AbortController();
      setLoading(true);

      let from: number;
      let to: number;
      const now = Date.now();

      if (win === "custom" && cFrom && cTo) {
        from = new Date(cFrom).getTime();
        to = new Date(cTo).getTime() + DAY_MS - 1;
        if (Number.isNaN(from) || Number.isNaN(to) || from >= to) {
          setLoading(false);
          return ctrl;
        }
      } else if (win !== "custom") {
        to = now;
        from = now - WINDOW_MS[win];
      } else {
        setLoading(false);
        return ctrl;
      }

      const clockP = api.statsClock("all", ctrl.signal, from, to);
      const rangeP =
        to - from <= DAY_MS
          ? Promise.all([
              api.statsRange(from, to, "all", ctrl.signal),
              api.queryTypes(from, to, "all", ctrl.signal),
              api.blockReasons(from, to, "all", ctrl.signal),
            ]).then(([r, qt, br]) => ({ range: r, types: qt, reasons: br }))
          : fetchRangeAggregated(from, to, "all", ctrl.signal);
      const hitsP = api.listHits(ctrl.signal, from, to);
      const listsP = api.lists(ctrl.signal).catch(() => null);

      Promise.all([rangeP, clockP, hitsP, listsP])
        .then(([data, c, hits, lists]) => {
          setRange(data.range);
          setTypes(data.types);
          setReasons(data.reasons);
          setClock(c.slots);
          setListHits(hits.lists);
          if (lists) setSubs(lists.subscriptions);
          setLoading(false);
        })
        .catch(() => setLoading(false));

      return ctrl;
    },
    [],
  );

  const subMap = useMemo(() => {
    const m = new Map<string, string>();
    for (const s of subs) m.set(s.id, s.name);
    return m;
  }, [subs]);

  useEffect(() => {
    const ctrl = fetchData(window, customFrom, customTo);
    return () => ctrl.abort();
  }, [window, customFrom, customTo, fetchData]);

  if (loading && !range)
    return <div className={styles.empty}>{t("stats.loading")}...</div>;

  const total = range?.total ?? 0;
  const blocked = range?.blocked ?? 0;
  const cached = range?.cached ?? 0;
  const blockPct = total > 0 ? ((blocked / total) * 100).toFixed(1) : "0";
  const cachePct = total > 0 ? ((cached / total) * 100).toFixed(1) : "0";

  const clockTotals = clock.map((s) => s.total);
  const clockBlocked = clock.map((s) => s.blocked);
  const clockCached = clock.map((s) => s.cached);

  const typeDonutData = types.slice(0, 8).map((entry, i) => ({
    label: typeName(entry.type),
    value: entry.count,
    color: DONUT_COLORS[i % DONUT_COLORS.length],
  }));

  const reasonDonutData = reasons.map((entry, i) => ({
    label: REASON_KEYS[entry.reason] ? t(REASON_KEYS[entry.reason]) : entry.reason,
    value: entry.count,
    color: i === 0 ? "var(--s-block)" : DONUT_COLORS[(i + 2) % DONUT_COLORS.length],
  }));

  const listDonutData = listHits.slice(0, 8).map((hit, i) => {
    let label = subMap.get(hit.list) ?? hit.list;
    if (hit.list === "own") label = t("stats.listOwn");
    return {
      label,
      value: hit.count,
      color: DONUT_COLORS[i % DONUT_COLORS.length],
    };
  });

  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <div className={styles.headRow}>
          <div>
            <h1 className={styles.title}>{t("stats.title")}</h1>
            <p className={styles.lead}>{t("stats.lead")}</p>
          </div>
          <div className={styles.windowPicker}>
            {(["24h", "7d", "14d", "30d"] as const).map((w) => (
              <button
                key={w}
                className={`${styles.windowBtn} ${window === w ? styles.windowActive : ""}`}
                onClick={() => setWindow(w)}
              >
                {t(`stats.window${w}` as MessageKey)}
              </button>
            ))}
            <button
              className={`${styles.windowBtn} ${window === "custom" ? styles.windowActive : ""}`}
              onClick={() => setWindow("custom")}
            >
              {t("stats.windowCustom")}
            </button>
          </div>
        </div>
        {window === "custom" && (
          <div className={styles.customRange}>
            <input
              type="date"
              className={styles.dateInput}
              value={customFrom}
              onChange={(e) => setCustomFrom(e.target.value)}
            />
            <span className={styles.dateSep}>&ndash;</span>
            <input
              type="date"
              className={styles.dateInput}
              value={customTo}
              onChange={(e) => setCustomTo(e.target.value)}
            />
          </div>
        )}
      </div>

      <div className={styles.kpis}>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiTotal")}</span>
          <span className={styles.kpiValue}>{nf.format(total)}</span>
          <Sparkline values={clockTotals} color="var(--signal)" />
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiBlocked")}</span>
          <span className={styles.kpiValue}>{nf.format(blocked)}</span>
          <span className={styles.kpiSub}>{blockPct} %</span>
          <Sparkline values={clockBlocked} color="var(--s-block)" />
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiCached")}</span>
          <span className={styles.kpiValue}>{nf.format(cached)}</span>
          <span className={styles.kpiSub}>{cachePct} %</span>
          <Sparkline values={clockCached} color="var(--s-cache)" />
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiClients")}</span>
          <span className={styles.kpiValue}>{nf.format(range?.activeClients ?? 0)}</span>
          <Sparkline values={clockTotals} color="var(--rewrite)" />
        </div>
        <div className={styles.kpi}>
          <span className={styles.kpiLabel}>{t("stats.kpiMedian")}</span>
          <span className={styles.kpiValue}>
            {range?.medianMs != null ? formatMedian(range.medianMs) : "—"}
          </span>
          <Sparkline values={clockTotals} color="#9673a6" />
        </div>
      </div>

      <div className={styles.clock}>
        <span className={styles.sectionTitle}>{t("stats.timeline")}</span>
        <AreaChart slots={clock} locale={locale} />
      </div>

      <div className={styles.donutRow}>
        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.queryTypes")}</span>
          {types.length > 0 ? (
            <DonutChart data={typeDonutData} />
          ) : (
            <div className={styles.empty}>{t("stats.noData")}</div>
          )}
        </div>

        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.blockReasons")}</span>
          {reasons.length > 0 ? (
            <DonutChart data={reasonDonutData} />
          ) : (
            <div className={styles.empty}>{t("stats.noData")}</div>
          )}
        </div>

        <div className={styles.card}>
          <span className={styles.cardTitle}>{t("stats.blockLists")}</span>
          {listDonutData.length > 0 ? (
            <DonutChart data={listDonutData} />
          ) : (
            <div className={styles.empty}>{t("stats.noData")}</div>
          )}
        </div>
      </div>

      <div className={styles.tablesRow}>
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
