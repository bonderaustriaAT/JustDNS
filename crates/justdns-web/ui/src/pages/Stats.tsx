import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";

import {
  api,
  type ClockSlot,
  type ListHit,
  type RangeStats,
  type ReasonCountEntry,
  type Service,
  type Subscription,
  type TypeCountEntry,
} from "../lib/api";
import { useI18n, type Vars } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Stats.module.css";

type Translate = (key: MessageKey, vars?: Vars) => string;

/** Median-Latenz, lokalisiert formatiert; nicht endliche Werte als Platzhalter. */
function makeMedianFormat(locale: string, t: Translate): (ms: number | null | undefined) => string {
  const fmt = (digits: number) =>
    new Intl.NumberFormat(locale, {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    });
  return (ms) => {
    if (ms == null || !Number.isFinite(ms)) return t("stats.medianNone");
    if (ms <= 0) return t("stats.medianUnder1");
    const digits = ms >= 10 ? 0 : ms >= 1 ? 1 : ms >= 0.1 ? 2 : 3;
    return t("stats.medianValue", { value: fmt(digits).format(ms) });
  };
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

/** Slot des Tagesrasters, tolerant gegen Knoten ohne die neueren Felder. */
type Slot = ClockSlot & {
  cached?: number;
  upstream?: number;
  clients?: number;
  medianMs?: number | null;
};

function slotNum(value: number | null | undefined): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}

function maxOf(values: number[], floor: number): number {
  return values.reduce((acc, v) => (v > acc ? v : acc), floor);
}

function minOf(values: number[], ceiling: number): number {
  return values.reduce((acc, v) => (v < acc ? v : acc), ceiling);
}

/** Achsenraster mit sauberem Schrittwert (1, 2, 5 mal Zehnerpotenz), nie zwei
 *  gleiche Beschriftungen. */
function axisScale(dataMax: number): { ticks: number[]; step: number; top: number } {
  const target = 5;
  const raw = Math.max(dataMax, 1) / target;
  const pow = 10 ** Math.floor(Math.log10(raw));
  const norm = raw / pow;
  const mult = norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 5 ? 5 : 10;
  const step = Math.max(1, mult * pow);
  const count = Math.max(1, Math.ceil(Math.max(dataMax, 1) / step));
  const ticks = Array.from({ length: count + 1 }, (_, i) => i * step);
  return { ticks, step, top: count * step };
}

function typeName(code: number): string {
  return TYPE_NAMES[code] ?? `TYPE${code}`;
}

function sum(values: number[]): number {
  return values.reduce((a, b) => a + b, 0);
}

/** Containerbreite in Pixeln; Callback-Ref, damit ein Knotenwechsel neu misst. */
function useElementWidth<T extends HTMLElement>(): [(node: T | null) => void, number] {
  const [node, setNode] = useState<T | null>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    if (!node) {
      setWidth(0);
      return;
    }
    const measure = () => setWidth(node.clientWidth);
    measure();
    if (typeof ResizeObserver !== "function") {
      globalThis.addEventListener("resize", measure);
      return () => globalThis.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => {
      observer.unobserve(node);
      observer.disconnect();
    };
  }, [node]);
  return [setNode, width];
}

/** Text mittig kuerzen, Laenge inklusive Auslassung. */
function clampMiddle(text: string, max: number): string {
  if (text.length <= max) return text;
  const keep = Math.max(max - 3, 2);
  const head = Math.ceil(keep / 2);
  const tail = keep - head;
  return `${text.slice(0, head)}...${tail > 0 ? text.slice(text.length - tail) : ""}`;
}

/** Listen-Kennung ohne Namen lesbar kuerzen: URL auf Host plus Dateiname,
 *  sonst mittig gekuerzt. Kaputte oder relative Werte bleiben unveraendert
 *  gekuerzt. */
function shortenListId(id: string, max = 34): string {
  const raw = id.trim();
  if (!raw) return id;
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) {
    try {
      const u = new URL(raw);
      const parts = u.pathname.split("/").filter(Boolean);
      const last = parts.length > 0 ? parts[parts.length - 1] : "";
      const host = u.host || raw;
      const short = last ? `${host}/${last}` : host;
      return clampMiddle(short, max);
    } catch {
      // kein gueltiger URL-Wert
    }
  }
  return clampMiddle(raw, max);
}

function DonutChart({
  data,
  size = 180,
}: {
  data: { label: string; value: number; color: string; title?: string }[];
  size?: number;
}) {
  const { locale, t } = useI18n();
  const [hover, setHover] = useState<number | null>(null);
  const pctFmt = useMemo(
    () => new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    [locale],
  );
  const total = sum(data.map((d) => d.value));
  if (total === 0) return null;
  const share = (value: number) => t("stats.percent", { value: pctFmt.format((value / total) * 100) });
  const cx = size / 2;
  const cy = size / 2;
  const r = size * 0.37;
  const sw = size * 0.17;

  let cum = 0;
  const arcs = data.map((d, i) => {
    const frac = d.value / total;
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
            <div className={styles.dcName} title={data[hover].title ?? data[hover].label}>
              {data[hover].label}
            </div>
            <div className={styles.dcVal}>{share(data[hover].value)}</div>
          </div>
        )}
      </div>
      <div className={styles.donutLegend}>
        {data.map((d, i) => (
          <div
            key={i}
            className={styles.legItem}
            title={d.title ?? d.label}
            onMouseEnter={() => setHover(i)}
            onMouseLeave={() => setHover(null)}
          >
            <span className={styles.legDot} style={{ background: d.color }} />
            <span className={styles.legName}>{d.label}</span>
            <span className={styles.legPct}>{share(d.value)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

/** Donut nur zeigen, wenn mindestens ein Wert groesser 0 ist. */
function hasDonutData(data: { value: number }[]): boolean {
  return data.length > 0 && sum(data.map((d) => d.value)) > 0;
}

const PLOT_H = 340;
const PAD_L = 62;
const PAD_R = 18;
const PAD_T = 14;
const PAD_B = 34;
const CHART_H = PLOT_H + PAD_T + PAD_B;

/** Zeitverlauf ueber die volle Kartenbreite: drei Serien, Fadenkreuz und ein
 *  Tooltip, das dem Zeiger folgt und an den Kartenrändern umklappt. */
function TimelineChart({ slots, locale }: { slots: Slot[]; locale: string }) {
  const { t } = useI18n();
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const [attachWrap, width] = useElementWidth<HTMLDivElement>();
  const [cursor, setCursor] = useState<{ idx: number; x: number; y: number } | null>(null);

  const attach = useCallback(
    (node: HTMLDivElement | null) => {
      wrapRef.current = node;
      attachWrap(node);
    },
    [attachWrap],
  );

  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const nfAxis = useMemo(
    () => new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }),
    [locale],
  );
  const tfShort = useMemo(
    () => new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }),
    [locale],
  );
  const tfLong = useMemo(
    () =>
      new Intl.DateTimeFormat(locale, {
        day: "2-digit",
        month: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
      }),
    [locale],
  );

  const series = useMemo(
    () => [
      {
        key: "total",
        name: t("stats.seriesTotal"),
        color: "var(--signal)",
        values: slots.map((s) => slotNum(s.total)),
      },
      {
        key: "cached",
        name: t("stats.kpiCached"),
        color: "var(--s-cache)",
        values: slots.map((s) => slotNum(s.cached)),
      },
      {
        key: "blocked",
        name: t("stats.kpiBlocked"),
        color: "var(--s-block)",
        values: slots.map((s) => slotNum(s.blocked)),
      },
    ],
    [slots, t],
  );

  const geom = useMemo(() => {
    if (slots.length < 2 || width <= 0) return null;
    const plotW = Math.max(40, width - PAD_L - PAD_R);
    const dataMax = series.reduce((acc, s) => maxOf(s.values, acc), 1);
    const axis = axisScale(dataMax);
    const max = axis.top;
    const step = plotW / (slots.length - 1);
    return {
      plotW,
      max,
      axis,
      step,
      yOf: (v: number) => PAD_T + PLOT_H - (v / max) * PLOT_H,
      xOf: (i: number) => PAD_L + i * step,
    };
  }, [slots.length, width, series]);

  // Cursor passt nicht mehr zur neuen Serie
  useEffect(() => {
    setCursor(null);
  }, [slots.length]);

  const pick = useCallback(
    (clientX: number, clientY: number) => {
      const wrap = wrapRef.current;
      if (!wrap || !geom) return;
      const rect = wrap.getBoundingClientRect();
      if (rect.width === 0) return;
      const rel = ((clientX - rect.left) / rect.width) * Math.max(width, 1);
      let idx = Math.round((rel - PAD_L) / geom.step);
      if (idx < 0) idx = 0;
      if (idx > slots.length - 1) idx = slots.length - 1;
      setCursor({ idx, x: clientX - rect.left, y: clientY - rect.top });
    },
    [geom, slots.length, width],
  );

  const moveBy = useCallback(
    (delta: number) => {
      if (!geom || slots.length === 0) return;
      setCursor((prev) => {
        const base = prev?.idx ?? slots.length - 1;
        let idx = base + delta;
        if (idx < 0) idx = 0;
        if (idx > slots.length - 1) idx = slots.length - 1;
        return { idx, x: geom.xOf(idx), y: geom.yOf(slotNum(slots[idx].total)) };
      });
    },
    [geom, slots],
  );

  const idx = cursor && cursor.idx < slots.length ? cursor.idx : null;
  const slot = idx != null ? slots[idx] : null;
  const labelEvery = geom
    ? Math.max(
        1,
        Math.round(slots.length / Math.max(4, Math.min(12, Math.floor(geom.plotW / 110)))),
      )
    : 1;

  let tipLeft = 0;
  let tipTop = 0;
  if (cursor && wrapRef.current) {
    const wrapRect = wrapRef.current.getBoundingClientRect();
    const tw = tipRef.current?.offsetWidth ?? 190;
    const th = tipRef.current?.offsetHeight ?? 110;
    tipLeft = cursor.x + 16;
    if (tipLeft + tw > wrapRect.width) tipLeft = cursor.x - tw - 16;
    if (tipLeft < 0) tipLeft = 0;
    tipTop = cursor.y - th - 14;
    if (tipTop < 0) tipTop = cursor.y + 18;
    if (tipTop + th > wrapRect.height) tipTop = Math.max(0, wrapRect.height - th);
  }

  const announce =
    slot != null && idx != null
      ? t("stats.timelineCursor", {
          time: t("stats.tipDate", { date: tfLong.format(new Date(slot.slotMs)) }),
          values: series.map((s) => `${s.name}: ${nf.format(s.values[idx] ?? 0)}`).join(", "),
        })
      : "";

  const endTouch = (e: React.PointerEvent) => {
    if (e.pointerType === "touch") setCursor(null);
  };

  return (
    <div className={styles.areaWrap} ref={attach}>
      {slots.length < 2 ? (
        <div className={styles.empty}>{t("stats.noData")}</div>
      ) : (
        <>
          <div
            className={styles.areaFocus}
            role="group"
            tabIndex={0}
            aria-label={t("stats.timeline")}
            onBlur={() => setCursor(null)}
            onKeyDown={(e) => {
              if (e.key === "ArrowLeft") {
                e.preventDefault();
                moveBy(-1);
              } else if (e.key === "ArrowRight") {
                e.preventDefault();
                moveBy(1);
              } else if (e.key === "Escape") {
                setCursor(null);
              }
            }}
          >
            <svg
              className={styles.areaSvg}
              width={width || undefined}
              height={CHART_H}
              viewBox={`0 0 ${Math.max(width, 1)} ${CHART_H}`}
              aria-hidden="true"
              focusable="false"
              onPointerMove={(e) => pick(e.clientX, e.clientY)}
              onPointerDown={(e) => pick(e.clientX, e.clientY)}
              onPointerUp={endTouch}
              onPointerCancel={endTouch}
              onPointerLeave={() => setCursor(null)}
            >
              {geom && (
                <>
                  <defs>
                    {series.map((s) => (
                      <linearGradient key={s.key} id={`tl-${s.key}`} x1="0" y1="0" x2="0" y2="1">
                        <stop offset="0%" stopColor={s.color} stopOpacity="0.34" />
                        <stop offset="100%" stopColor={s.color} stopOpacity="0.02" />
                      </linearGradient>
                    ))}
                  </defs>

                  {geom.axis.ticks.map((val, i) => {
                    const y = geom.yOf(val);
                    // k-Form nur bei durch 1000 teilbarem Schritt, sonst Vollwert
                    const label =
                      geom.axis.step % 1000 === 0 && val >= 1000
                        ? `${nfAxis.format(val / 1000)}k`
                        : nfAxis.format(val);
                    return (
                      <g key={i}>
                        <line
                          x1={PAD_L}
                          y1={y}
                          x2={PAD_L + geom.plotW}
                          y2={y}
                          stroke="var(--line)"
                          strokeWidth="1"
                        />
                        <text
                          x={PAD_L - 10}
                          y={y + 4}
                          textAnchor="end"
                          fill="var(--text-faint)"
                          fontSize="11"
                        >
                          {label}
                        </text>
                      </g>
                    );
                  })}

                  {slots.map((s, i) =>
                    i % labelEvery === 0 ? (
                      <text
                        key={s.slotMs}
                        x={geom.xOf(i)}
                        y={CHART_H - 10}
                        textAnchor="middle"
                        fill="var(--text-faint)"
                        fontSize="11"
                      >
                        {tfShort.format(new Date(s.slotMs))}
                      </text>
                    ) : null,
                  )}

                  {series.map((s) => {
                    const line = s.values
                      .map((v, i) => `${geom.xOf(i).toFixed(2)},${geom.yOf(v).toFixed(2)}`)
                      .join(" ");
                    const base = PAD_T + PLOT_H;
                    return (
                      <g key={s.key}>
                        <polygon
                          points={`${PAD_L},${base} ${line} ${(PAD_L + geom.plotW).toFixed(2)},${base}`}
                          fill={`url(#tl-${s.key})`}
                        />
                        <polyline
                          points={line}
                          fill="none"
                          stroke={s.color}
                          strokeWidth="2"
                          strokeLinejoin="round"
                          strokeLinecap="round"
                        />
                      </g>
                    );
                  })}

                  {idx != null && (
                    <>
                      <line
                        x1={geom.xOf(idx)}
                        y1={PAD_T}
                        x2={geom.xOf(idx)}
                        y2={PAD_T + PLOT_H}
                        stroke="var(--line-strong)"
                        strokeWidth="1"
                        strokeDasharray="4 4"
                      />
                      {series.map((s) => (
                        <circle
                          key={s.key}
                          cx={geom.xOf(idx)}
                          cy={geom.yOf(s.values[idx] ?? 0)}
                          r="4.5"
                          fill={s.color}
                          stroke="var(--surface)"
                          strokeWidth="2"
                        />
                      ))}
                    </>
                  )}
                </>
              )}
            </svg>
          </div>
          <div className={styles.liveRegion} aria-live="polite">
            {announce}
          </div>
          {idx != null && slot && (
            <div
              className={styles.chartTooltip}
              ref={tipRef}
              style={{ left: `${tipLeft.toFixed(1)}px`, top: `${tipTop.toFixed(1)}px` }}
            >
              <span className={styles.ttDate}>
                {t("stats.tipDate", { date: tfLong.format(new Date(slot.slotMs)) })}
              </span>
              {series.map((s) => (
                <span key={s.key} className={styles.ttLine}>
                  <span className={styles.ttDot} style={{ background: s.color }} />
                  <span className={styles.ttName}>{s.name}</span>
                  <span className={styles.ttVal}>{nf.format(s.values[idx] ?? 0)}</span>
                </span>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}

const SPARK_W = 200;
const SPARK_H = 40;
const SPARK_TOP = 10;

interface TileProps {
  id: string;
  label: string;
  value: string;
  sub?: string | null;
  color: string;
  times: number[];
  values: number[];
  format: (value: number) => string;
  compare: string | null;
  compareTone: "up" | "down" | "flat";
  note?: string | null;
}

/** Kennzahl-Kachel mit eigener Serie, Fadenkreuz und kleinem Tooltip. */
function KpiTile({
  id,
  label,
  value,
  sub,
  color,
  times,
  values,
  format,
  compare,
  compareTone,
  note,
}: TileProps) {
  const { locale, t } = useI18n();
  const sparkRef = useRef<HTMLDivElement | null>(null);
  const tipRef = useRef<HTMLSpanElement>(null);
  const [attachSpark, sparkWidth] = useElementWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);

  const attach = useCallback(
    (node: HTMLDivElement | null) => {
      sparkRef.current = node;
      attachSpark(node);
    },
    [attachSpark],
  );

  const gradId = useMemo(() => `sp-${id.replace(/[^a-zA-Z0-9]/g, "")}-${values.length}`, [
    id,
    values.length,
  ]);
  const tf = useMemo(
    () => new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }),
    [locale],
  );

  const shape = useMemo(() => {
    if (values.length < 2) return null;
    const max = maxOf(values, Number.NEGATIVE_INFINITY);
    const min = minOf(values, Number.POSITIVE_INFINITY);
    const range = max - min || 1;
    const ys = values.map(
      (v) => SPARK_H - ((v - min) / range) * (SPARK_H * 0.74) - SPARK_H * 0.13,
    );
    const points = ys
      .map((y, i) => `${((i / (values.length - 1)) * SPARK_W).toFixed(2)},${y.toFixed(2)}`)
      .join(" ");
    return { ys, points };
  }, [values]);

  // Index passt nicht mehr zur neuen Serie
  useEffect(() => {
    setHover(null);
  }, [values.length]);

  const pick = useCallback(
    (clientX: number) => {
      const node = sparkRef.current;
      if (!node || values.length < 2) return;
      const rect = node.getBoundingClientRect();
      if (rect.width === 0) return;
      let idx = Math.round(((clientX - rect.left) / rect.width) * (values.length - 1));
      if (idx < 0) idx = 0;
      if (idx > values.length - 1) idx = values.length - 1;
      setHover(idx);
    },
    [values.length],
  );

  const endTouch = (e: React.PointerEvent) => {
    if (e.pointerType === "touch") setHover(null);
  };

  const idx = hover != null && hover < values.length ? hover : null;
  const pct = idx != null ? idx / Math.max(1, values.length - 1) : 0;
  const toneClass =
    compareTone === "up"
      ? styles.trendUp
      : compareTone === "down"
        ? styles.trendDown
        : styles.trendFlat;

  // Tooltip in die Kachelbreite klammern
  let tipLeft = 0;
  if (idx != null) {
    const box = sparkWidth > 0 ? sparkWidth : 0;
    const tw = tipRef.current?.offsetWidth ?? 92;
    tipLeft = pct * box - tw / 2;
    if (tipLeft + tw > box) tipLeft = box - tw;
    if (tipLeft < 0) tipLeft = 0;
  }

  return (
    <div className={styles.kpi}>
      <span className={styles.kpiLabel}>{label}</span>
      <span className={styles.kpiValue}>{value}</span>
      {sub ? <span className={styles.kpiSub}>{sub}</span> : null}
      {/* Zeile haelt ihre Hoehe auch ohne Vergleichswert und ohne Hinweis */}
      <div className={styles.kpiTrend}>
        <span className={`${styles.trendMark} ${toneClass}`}>{compare ?? " "}</span>
        {note ? (
          <span className={styles.kpiNote} title={note}>
            <span className={styles.noteMark} aria-hidden="true">
              *
            </span>
            <span className={styles.noteTag}>{t("stats.figuresApproxTag")}</span>
            <span className={styles.srOnly}>{note}</span>
          </span>
        ) : null}
      </div>
      {shape && (
        <div
          className={styles.spark}
          ref={attach}
          onPointerMove={(e) => pick(e.clientX)}
          onPointerDown={(e) => pick(e.clientX)}
          onPointerUp={endTouch}
          onPointerCancel={endTouch}
          onPointerLeave={() => setHover(null)}
        >
          <svg
            className={styles.sparkSvg}
            viewBox={`0 0 ${SPARK_W} ${SPARK_H}`}
            preserveAspectRatio="none"
          >
            <defs>
              <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor={color} stopOpacity="0.26" />
                <stop offset="100%" stopColor={color} stopOpacity="0" />
              </linearGradient>
            </defs>
            <polygon
              points={`${shape.points} ${SPARK_W},${SPARK_H} 0,${SPARK_H}`}
              fill={`url(#${gradId})`}
            />
            <polyline
              points={shape.points}
              fill="none"
              stroke={color}
              strokeWidth="1.6"
              vectorEffect="non-scaling-stroke"
              strokeLinejoin="round"
            />
          </svg>
          {idx != null && (
            <>
              <span className={styles.sparkCross} style={{ left: `${(pct * 100).toFixed(2)}%` }} />
              <span
                className={styles.sparkDot}
                style={{
                  left: `${(pct * 100).toFixed(2)}%`,
                  top: `${(SPARK_TOP + shape.ys[idx]).toFixed(2)}px`,
                  background: color,
                }}
              />
              <span
                className={styles.miniTip}
                ref={tipRef}
                style={{ left: `${tipLeft.toFixed(1)}px` }}
              >
                <span className={styles.miniTipTime}>
                  {times[idx] != null
                    ? t("stats.tipTime", { time: tf.format(new Date(times[idx])) })
                    : ""}
                </span>
                <span className={styles.miniTipVal}>{format(values[idx])}</span>
              </span>
            </>
          )}
        </div>
      )}
    </div>
  );
}

/** Tageweise Summen, Top-Listen, Typen und Gruende. Aktive Geraete und
 *  Median-Latenz bleiben leer, die liefert statsWindowFigures fuer das
 *  ganze Fenster. */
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

/** Addierbare Summen des Vorzeitraums aus dem Slot-Raster. Geräte und Median
 *  lassen sich aus Slots nicht vergleichbar bilden und fehlen deshalb. */
interface PeriodTotals {
  total: number;
  blocked: number;
  cached: number;
  upstream: number;
}

function sumSlots(slots: Slot[]): PeriodTotals {
  const out: PeriodTotals = { total: 0, blocked: 0, cached: 0, upstream: 0 };
  for (const s of slots) {
    out.total += slotNum(s.total);
    out.blocked += slotNum(s.blocked);
    out.cached += slotNum(s.cached);
    out.upstream += slotNum(s.upstream);
  }
  return out;
}

export function Stats() {
  const { t, locale } = useI18n();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const nf1 = useMemo(
    () => new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    [locale],
  );
  const medianFormat = useMemo(() => makeMedianFormat(locale, t), [locale, t]);

  const [range, setRange] = useState<RangeStats | null>(null);
  const [types, setTypes] = useState<TypeCountEntry[]>([]);
  const [reasons, setReasons] = useState<ReasonCountEntry[]>([]);
  const [listHits, setListHits] = useState<ListHit[]>([]);
  const [subs, setSubs] = useState<Subscription[]>([]);
  const [services, setServices] = useState<Service[]>([]);
  const [clock, setClock] = useState<Slot[]>([]);
  const [slotMinutes, setSlotMinutes] = useState(0);
  const [previous, setPrevious] = useState<PeriodTotals | null>(null);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const [approxFigures, setApproxFigures] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const [placeholder, setPlaceholder] = useState(false);
  const kpisRef = useRef<HTMLDivElement | null>(null);
  const [kpiRowHeight, setKpiRowHeight] = useState(0);
  const [timeWindow, setTimeWindow] = useState<TimeWindow>("24h");
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");

  const bounds = useMemo((): { from: number; to: number } | null => {
    const now = Date.now();
    if (timeWindow === "custom") {
      if (!customFrom || !customTo) return null;
      const from = new Date(customFrom).getTime();
      const to = new Date(customTo).getTime() + DAY_MS - 1;
      if (Number.isNaN(from) || Number.isNaN(to) || from >= to) return null;
      return { from, to };
    }
    return { from: now - WINDOW_MS[timeWindow], to: now };
  }, [timeWindow, customFrom, customTo]);

  const fetchData = useCallback((from: number, to: number) => {
    const ctrl = new AbortController();
    setLoading(true);
    setFailed(false);

    const clockP = api.statsClock("all", ctrl.signal, from, to);
    const longWindow = to - from > DAY_MS;
    const rangeP = longWindow
      ? // Geraete und Median fuer das ganze Fenster, Rest tageweise
        Promise.all([
          fetchRangeAggregated(from, to, "all", ctrl.signal),
          api.statsWindowFigures(from, to, "all", ctrl.signal),
        ]).then(([agg, fig]) => ({
          ...agg,
          range: { ...agg.range, activeClients: fig.activeClients, medianMs: fig.medianMs },
        }))
      : Promise.all([
          api.statsRange(from, to, "all", ctrl.signal),
          api.queryTypes(from, to, "all", ctrl.signal),
          api.blockReasons(from, to, "all", ctrl.signal),
        ]).then(([r, qt, br]) => ({ range: r, types: qt, reasons: br }));
    const hitsP = api.listHits(ctrl.signal, from, to);
    const listsP = api.lists(ctrl.signal).catch(() => null);
    const servicesP = api.services(ctrl.signal).catch(() => null);

    Promise.all([rangeP, clockP, hitsP, listsP, servicesP])
      .then(([data, c, hits, lists, svcs]) => {
        if (ctrl.signal.aborted) return;
        setRange(data.range);
        setTypes(data.types);
        setReasons(data.reasons);
        setApproxFigures(longWindow);
        setClock(c.slots as Slot[]);
        setSlotMinutes(c.slotMinutes);
        setListHits(hits.lists);
        if (lists) setSubs(lists.subscriptions);
        if (svcs) setServices(svcs);
        setLoading(false);
      })
      .catch(() => {
        // abgebrochene Abrufe sind kein Fehler
        if (ctrl.signal.aborted) return;
        setFailed(true);
        setLoading(false);
      });

    return ctrl;
  }, []);

  const subMap = useMemo(() => {
    const m = new Map<string, string>();
    for (const s of subs) m.set(s.id, s.name);
    return m;
  }, [subs]);

  // Dienst-Kennungen (svc:<id>) auf den Katalognamen abbilden
  const serviceMap = useMemo(() => {
    const m = new Map<string, string>();
    for (const s of services) m.set(s.listId, s.name);
    return m;
  }, [services]);

  useEffect(() => {
    if (!bounds) {
      setLoading(false);
      setFailed(false);
      return;
    }
    const ctrl = fetchData(bounds.from, bounds.to);
    return () => ctrl.abort();
  }, [bounds, fetchData, reloadKey]);

  // Vorzeitraum: ein einzelner Slot-Abruf, getrennt vom Hauptabruf.
  useEffect(() => {
    if (!bounds) {
      setPrevious(null);
      return;
    }
    const span = bounds.to - bounds.from;
    const ctrl = new AbortController();
    setPrevious(null);
    api
      .statsClock("all", ctrl.signal, bounds.from - span, bounds.from)
      .then((c) => {
        if (ctrl.signal.aborted) return;
        setPrevious(sumSlots(c.slots as Slot[]));
      })
      .catch(() => {
        if (ctrl.signal.aborted) return;
        setPrevious(null);
      });
    return () => ctrl.abort();
  }, [bounds, reloadKey]);

  const periodLabel = t(
    timeWindow === "24h"
      ? "stats.comparePrevDay"
      : timeWindow === "7d"
        ? "stats.comparePrevWeek"
        : "stats.comparePrevPeriod",
  );

  const compareOf = useCallback(
    (
      current: number | null,
      prev: number | null,
      upIsGood: boolean,
    ): { text: string | null; tone: "up" | "down" | "flat" } => {
      if (current == null || prev == null || prev <= 0) return { text: null, tone: "flat" };
      const delta = ((current - prev) / prev) * 100;
      const mark = delta > 0.05 ? "+" : delta < -0.05 ? "-" : "±";
      const text = t("stats.compare", {
        delta: `${mark}${nf1.format(Math.abs(delta))} %`,
        period: periodLabel,
      });
      if (Math.abs(delta) <= 0.05) return { text, tone: "flat" };
      const good = delta > 0 ? upIsGood : !upIsGood;
      return { text, tone: good ? "up" : "down" };
    },
    [t, nf1, periodLabel],
  );

  const noPeriod = timeWindow === "custom" && !bounds;
  const refreshing = loading && !failed && !noPeriod;

  // Platzhalter erst nach kurzer Verzoegerung: kein Aufblitzen bei schnellen Antworten
  useEffect(() => {
    if (!refreshing) {
      setPlaceholder(false);
      return;
    }
    const id = window.setTimeout(() => {
      setKpiRowHeight(kpisRef.current?.getBoundingClientRect().height ?? 0);
      setPlaceholder(true);
    }, 250);
    return () => window.clearTimeout(id);
  }, [refreshing]);

  if (loading && !range && !failed)
    return <div className={styles.empty}>{t("stats.loading")}...</div>;

  const total = range?.total ?? 0;
  const blocked = range?.blocked ?? 0;
  const cached = range?.cached ?? 0;
  const upstream = range?.upstream ?? 0;
  const clients = range?.activeClients ?? 0;
  const blockPct = total > 0 ? nf1.format((blocked / total) * 100) : "0";
  const cachePct = total > 0 ? nf1.format((cached / total) * 100) : "0";
  const upstreamPct = total > 0 ? nf1.format((upstream / total) * 100) : "0";

  const times = clock.map((s) => s.slotMs);
  // Slots ohne Median nicht als 0 zeichnen
  const medianSlots = clock.filter(
    (s) => typeof s.medianMs === "number" && Number.isFinite(s.medianMs),
  );

  const tile = (
    id: string,
    label: MessageKey,
    value: string,
    sub: string | null,
    color: string,
    slotTimes: number[],
    values: number[],
    format: (v: number) => string,
    current: number | null,
    prev: number | null,
    upIsGood: boolean,
    note?: string | null,
  ): TileProps => {
    const c = compareOf(current, prev, upIsGood);
    return {
      id,
      label: t(label),
      value,
      sub,
      color,
      times: slotTimes,
      values,
      format,
      compare: c.text,
      compareTone: c.tone,
      note,
    };
  };

  const approxNote = approxFigures ? t("stats.figuresApprox") : null;

  const tiles: TileProps[] = [
    tile(
      "total",
      "stats.kpiTotal",
      nf.format(total),
      null,
      "var(--signal)",
      times,
      clock.map((s) => slotNum(s.total)),
      (v) => `${nf.format(v)} ${t("stats.unitQueries")}`,
      total,
      previous?.total ?? null,
      true,
    ),
    tile(
      "blocked",
      "stats.kpiBlocked",
      nf.format(blocked),
      `${blockPct} %`,
      "var(--s-block)",
      times,
      clock.map((s) => slotNum(s.blocked)),
      (v) => `${nf.format(v)} ${t("stats.unitBlocked")}`,
      blocked,
      previous?.blocked ?? null,
      false,
    ),
    tile(
      "cached",
      "stats.kpiCached",
      nf.format(cached),
      `${cachePct} %`,
      "var(--s-cache)",
      times,
      clock.map((s) => slotNum(s.cached)),
      (v) => `${nf.format(v)} ${t("stats.unitCached")}`,
      cached,
      previous?.cached ?? null,
      true,
    ),
    tile(
      "upstream",
      "stats.kpiUpstream",
      nf.format(upstream),
      `${upstreamPct} %`,
      "var(--rewrite)",
      times,
      clock.map((s) => slotNum(s.upstream)),
      (v) => `${nf.format(v)} ${t("stats.unitUpstream")}`,
      upstream,
      previous?.upstream ?? null,
      false,
    ),
    // Geräte und Median ohne Vergleich: aus Slots nicht vergleichbar
    tile(
      "clients",
      "stats.kpiClients",
      nf.format(clients),
      null,
      "var(--s-rw)",
      times,
      clock.map((s) => slotNum(s.clients)),
      (v) => `${nf.format(v)} ${t("stats.unitClients")}`,
      null,
      null,
      true,
      approxNote,
    ),
    tile(
      "median",
      "stats.kpiMedian",
      medianFormat(range?.medianMs),
      null,
      "var(--violet)",
      medianSlots.map((s) => s.slotMs),
      medianSlots.map((s) => slotNum(s.medianMs)),
      (v) => medianFormat(v),
      null,
      null,
      false,
      approxNote,
    ),
  ];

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
    const named = subMap.get(hit.list) ?? serviceMap.get(hit.list);
    let label = named ?? shortenListId(hit.list);
    let full = named ?? hit.list;
    if (hit.list === "own") {
      label = t("stats.listOwn");
      full = label;
    }
    return {
      label,
      title: full,
      value: hit.count,
      color: DONUT_COLORS[i % DONUT_COLORS.length],
    };
  });

  const blockShareData = [
    { label: t("stats.kpiBlocked"), value: blocked, color: "var(--s-block)" },
    { label: t("stats.donutPassed"), value: Math.max(total - blocked, 0), color: "var(--signal)" },
  ];

  const topBlockedMax = maxOf(
    (range?.topBlocked ?? []).map((e) => e.count),
    1,
  );
  const topClientsMax = maxOf(
    (range?.topClients ?? []).map((e) => e.count),
    1,
  );

  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <div className={styles.headRow}>
          <div>
            <h1 className={styles.title}>{t("stats.title")}</h1>
            <p className={styles.lead}>{t("stats.lead")}</p>
          </div>
          <div className={styles.windowPicker} role="group" aria-label={t("stats.windowPicker")}>
            {(["24h", "7d", "14d", "30d"] as const).map((w) => (
              <button
                key={w}
                type="button"
                aria-pressed={timeWindow === w}
                className={`${styles.windowBtn} ${timeWindow === w ? styles.windowActive : ""}`}
                onClick={() => setTimeWindow(w)}
              >
                {t(`stats.window${w}` as MessageKey)}
              </button>
            ))}
            <button
              type="button"
              aria-pressed={timeWindow === "custom"}
              className={`${styles.windowBtn} ${timeWindow === "custom" ? styles.windowActive : ""}`}
              onClick={() => setTimeWindow("custom")}
            >
              {t("stats.windowCustom")}
            </button>
          </div>
        </div>
        {timeWindow === "custom" && (
          <div className={styles.customRange}>
            <input
              type="date"
              className={styles.dateInput}
              value={customFrom}
              onChange={(e) => setCustomFrom(e.target.value)}
            />
            <span className={styles.dateSep}>{t("stats.dateSep")}</span>
            <input
              type="date"
              className={styles.dateInput}
              value={customTo}
              onChange={(e) => setCustomTo(e.target.value)}
            />
          </div>
        )}
      </div>

      <div className={styles.statusRow} aria-live="polite">
        {refreshing ? (
          <span className={styles.updating}>
            <span className={styles.updateDot} />
            {t("stats.updating")}
          </span>
        ) : null}
      </div>

      {failed ? (
        <div className={styles.notice} role="alert">
          <span className={styles.noticeTitle}>{t("stats.loadFailed")}</span>
          <span className={styles.noticeText}>{t("stats.loadFailedHint")}</span>
          <button
            type="button"
            className={styles.noticeAction}
            onClick={() => setReloadKey((n) => n + 1)}
          >
            {t("stats.retry")}
          </button>
        </div>
      ) : noPeriod ? (
        <div className={styles.notice}>
          <span className={styles.noticeTitle}>{t("stats.customNone")}</span>
          <span className={styles.noticeText}>{t("stats.customNoneHint")}</span>
        </div>
      ) : (
        <div className={styles.bodyWrap}>
        <div className={`${styles.body} ${placeholder ? styles.bodyHidden : ""}`}>
        <div className={styles.kpis} ref={kpisRef}>
          {tiles.map((item) => (
            <KpiTile key={item.id} {...item} />
          ))}
        </div>

        <div className={styles.timeline}>
          <div className={styles.timelineHead}>
            <div>
              <span className={styles.sectionTitle}>{t("stats.timeline")}</span>
              {slotMinutes > 0 && (
                <div className={styles.sectionNote}>
                  {t("stats.timelineGrid", { minutes: slotMinutes })}
                </div>
              )}
            </div>
            <div className={styles.areaLegend}>
              <span className={styles.legendItem}>
                <span className={styles.legendDot} style={{ background: "var(--signal)" }} />
                {t("stats.seriesTotal")}
              </span>
              <span className={styles.legendItem}>
                <span className={styles.legendDot} style={{ background: "var(--s-cache)" }} />
                {t("stats.kpiCached")}
              </span>
              <span className={styles.legendItem}>
                <span className={styles.legendDot} style={{ background: "var(--s-block)" }} />
                {t("stats.kpiBlocked")}
              </span>
            </div>
          </div>
          <TimelineChart slots={clock} locale={locale} />
        </div>

        <div className={styles.donutRow}>
          <div className={styles.card}>
            <span className={styles.cardTitle}>{t("stats.queryTypes")}</span>
            {hasDonutData(typeDonutData) ? (
              <DonutChart data={typeDonutData} />
            ) : (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>

          <div className={styles.card}>
            <span className={styles.cardTitle}>{t("stats.blockReasons")}</span>
            {hasDonutData(reasonDonutData) ? (
              <DonutChart data={reasonDonutData} />
            ) : (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>

          <div className={styles.card}>
            <span className={styles.cardTitle}>{t("stats.blockLists")}</span>
            {hasDonutData(listDonutData) ? (
              <DonutChart data={listDonutData} />
            ) : (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>

          <div className={styles.card}>
            <span className={styles.cardTitle}>{t("stats.blockShare")}</span>
            {hasDonutData(blockShareData) ? (
              <DonutChart data={blockShareData} />
            ) : (
              <div className={styles.empty}>{t("stats.noData")}</div>
            )}
          </div>
        </div>

        <div className={styles.tablesRow}>
          <div className={styles.card}>
            <Link className={styles.cardTitle} to="/protokoll">{t("stats.topBlocked")}</Link>
            <div className={styles.list}>
              {(range?.topBlocked ?? []).map((entry) => (
                <Link key={entry.name} className={styles.listRow} to={`/protokoll?q=${encodeURIComponent(entry.name)}`}>
                  <span className={styles.listName} title={entry.name}>
                    {entry.name}
                  </span>
                  <span className={styles.listMeta}>
                    <span className={styles.listShare}>
                      <span
                        style={{
                          width: `${((entry.count / topBlockedMax) * 100).toFixed(1)}%`,
                          background: "var(--s-block)",
                        }}
                      />
                    </span>
                    <span className={styles.listCount}>{nf.format(entry.count)}</span>
                  </span>
                </Link>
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
                  <span className={styles.listName} title={entry.name ?? entry.client}>
                    {entry.name ?? entry.client}
                  </span>
                  <span className={styles.listMeta}>
                    <span className={styles.listShare}>
                      <span
                        style={{
                          width: `${((entry.count / topClientsMax) * 100).toFixed(1)}%`,
                          background: "var(--signal)",
                        }}
                      />
                    </span>
                    <span className={styles.listCount}>{nf.format(entry.count)}</span>
                  </span>
                </div>
              ))}
              {(range?.topClients ?? []).length === 0 && (
                <div className={styles.empty}>{t("stats.noData")}</div>
              )}
            </div>
          </div>
        </div>
        </div>
        {placeholder && (
          <div className={styles.skeleton} aria-hidden="true">
            <div
              className={styles.skKpis}
              style={{ blockSize: kpiRowHeight ? `${kpiRowHeight}px` : undefined }}
            >
              {[0, 1, 2, 3, 4, 5].map((i) => (
                <div key={i} className={styles.skTile}>
                  <span className={styles.skBar} style={{ inlineSize: "44%" }} />
                  <span className={styles.skBarWide} style={{ inlineSize: "62%" }} />
                  <span className={styles.skBar} style={{ inlineSize: "28%" }} />
                  <span className={styles.skSpark} />
                </div>
              ))}
            </div>
            <div className={styles.skCard} style={{ flex: "1.5 1 0" }} />
            <div className={styles.skRow3}>
              <div className={styles.skCard} />
              <div className={styles.skCard} />
              <div className={styles.skCard} />
            </div>
            <div className={styles.skRow2}>
              <div className={styles.skCard} />
              <div className={styles.skCard} />
            </div>
          </div>
        )}
        </div>
      )}
    </div>
  );
}
