import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { ClockSlot } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./DayClock.module.css";

/** Geometry of the 540 unit dial. */
const C = 260;
const R0 = 160;
const LEN = 72;
const QUARTER_MS = 15 * 60_000;
const FLASH_GAP_MS = 2_600;
const SPARK_GAP_MS = 450;
/** Touch slack in minutes around a ray. */
const TOUCH_TOL_MIN = 6;

const coarse = (pt: string) => pt === "touch" || pt === "pen";

export type ClockMode = "h" | "q";

export interface ClockRange {
  fromMs: number;
  toMs: number;
  /** True when the range ends at the current slot. */
  toNow: boolean;
  total: number;
  blocked: number;
  cached: number;
}

interface Group {
  a: number;
  b: number;
  /** Local minute of day where the group starts. */
  m0: number;
  span: number;
}

interface Sel {
  g0: number;
  g1: number;
}

export interface DayClockProps {
  slots: ClockSlot[];
  mode: ClockMode;
  /** Center content while nothing is selected. */
  idle: ReactNode;
  /** Median of the selected range, once loaded. */
  rangeMedianMs?: number | null;
  /** Cumulative counters; growth between renders plays live dots. */
  liveTotal?: number;
  liveBlocked?: number;
  /** Fired with the hovered, pinned or dragged range, null for "now". */
  onRange?: (range: ClockRange | null, pinned: boolean) => void;
  /** Bumped from outside to drop the pinned range. */
  clearToken?: number;
  ariaLabel: string;
}

function minuteOfDay(ms: number): number {
  const d = new Date(ms);
  return d.getHours() * 60 + d.getMinutes();
}

/** Start of today, local time. */
function startOfDay(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

type TFn = ReturnType<typeof useI18n>["t"];

/** Range text, parts before midnight marked as yesterday. */
export function clockRangeText(
  range: { fromMs: number; toMs: number; toNow: boolean },
  t: TFn,
  time: (ms: number) => string,
  nowMs = Date.now(),
): string {
  const midnight = startOfDay(nowMs);
  const fromY = range.fromMs < midnight;
  const toY = range.toMs - 1 < midnight;
  const from = fromY ? t("clock.yesterday", { time: time(range.fromMs) }) : time(range.fromMs);
  const to = range.toNow
    ? t("clock.now")
    : fromY && !toY
      ? t("clock.today", { time: time(range.toMs) })
      : time(range.toMs);
  return t("clock.rangeLabel", { from, to });
}

function pt(deg: number, r: number): [number, number] {
  const a = ((deg - 90) * Math.PI) / 180;
  return [C + Math.cos(a) * r, C + Math.sin(a) * r];
}

function fmt(p: [number, number]): string {
  return `${p[0].toFixed(1)} ${p[1].toFixed(1)}`;
}

/** A ray drawn upright at 12 o'clock, rotated into place later. */
function bar(r1: number, r2: number, w: number, rr: number): string {
  const x = C - w / 2;
  const y1 = C - r1;
  const y2 = C - r2;
  const r = Math.max(0, Math.min(rr, w / 2, (r2 - r1) / 2));
  return `M${x} ${y1.toFixed(1)}V${(y2 + r).toFixed(1)}Q${x} ${y2.toFixed(1)} ${x + r} ${y2.toFixed(1)}H${x + w - r}Q${x + w} ${y2.toFixed(1)} ${x + w} ${(y2 + r).toFixed(1)}V${y1.toFixed(1)}Z`;
}

function buildGroups(slots: ClockSlot[], mode: ClockMode): Group[] {
  const n = slots.length;
  if (!n) return [];
  if (mode === "q") {
    return slots.map((s, i) => ({ a: i, b: i, m0: minuteOfDay(s.slotMs), span: 15 }));
  }
  const hourOf = (i: number) => new Date(slots[i].slotMs).getHours();
  const lastHour = hourOf(n - 1);
  let i0 = 0;
  // Oldest quarters share the angle of the current hour, skip them.
  while (i0 < 4 && i0 < n && hourOf(i0) === lastHour) i0 += 1;
  const out: Group[] = [];
  for (let x = i0; x < n; ) {
    const hh = hourOf(x);
    const a = x;
    while (x < n && hourOf(x) === hh) x += 1;
    out.push({ a, b: x - 1, m0: hh * 60, span: 60 });
  }
  return out;
}

function hm(m: number): string {
  const v = ((m % 1440) + 1440) % 1440;
  return `${String(Math.floor(v / 60)).padStart(2, "0")}:${String(v % 60).padStart(2, "0")}`;
}

export function DayClock({
  slots,
  mode,
  idle,
  rangeMedianMs,
  liveTotal,
  liveBlocked,
  onRange,
  clearToken,
  ariaLabel,
}: DayClockProps) {
  const { t, locale } = useI18n();
  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);
  const nf1 = useMemo(
    () => new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    [locale],
  );
  const groups = useMemo(() => buildGroups(slots, mode), [slots, mode]);
  const [sel, setSelState] = useState<Sel | null>(null);
  const [pin, setPinState] = useState<Sel | null>(null);
  const [holding, setHolding] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const svgRef = useRef<SVGSVGElement>(null);
  const fxRef = useRef<SVGGElement>(null);
  const rimRef = useRef<SVGCircleElement>(null);
  const dialRef = useRef<HTMLElement>(null);
  const drag = useRef<{ a: number; moved: boolean; last: number } | null>(null);
  const touch = useRef({ anchor: -1, hold: false, timer: 0 });
  const kbAnchor = useRef(-1);
  const grown = useRef(false);

  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(id);
  }, []);

  // New grid: drop selections that point into the old one.
  useEffect(() => {
    setSelState(null);
    setPinState(null);
  }, [mode]);

  useEffect(() => {
    if (clearToken) setPinState(null);
  }, [clearToken]);

  const cur = sel ?? pin;

  const rangeOf = useCallback(
    (r: Sel): ClockRange => {
      const g0 = groups[r.g0];
      const g1 = groups[r.g1];
      let total = 0;
      let blocked = 0;
      let cached = 0;
      for (let x = g0.a; x <= g1.b; x += 1) {
        total += slots[x].total;
        blocked += slots[x].blocked;
        cached += slots[x].cached;
      }
      const toNow = r.g1 === groups.length - 1;
      const end = slots[g1.b].slotMs + QUARTER_MS;
      return {
        fromMs: slots[g0.a].slotMs,
        toMs: toNow ? Math.min(end, Date.now()) : end,
        toNow,
        total,
        blocked,
        cached,
      };
    },
    [groups, slots],
  );

  const range = cur && groups[cur.g1] ? rangeOf(cur) : null;
  const rangeKey = range ? `${range.fromMs}-${range.toMs}-${pin && !sel ? 1 : 0}` : "";
  const onRangeRef = useRef(onRange);
  onRangeRef.current = onRange;
  useEffect(() => {
    onRangeRef.current?.(range, !!pin && !sel);
    // rangeKey covers range and pin state
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rangeKey]);

  const label = (r: Sel): string => {
    const g0 = groups[r.g0];
    const g1 = groups[r.g1];
    // Uhrdaten noch nicht da
    if (!g0 || !g1 || !slots[g0.a]) return "";
    const last = r.g1 === groups.length - 1;
    // ms aus den Slots: Stundengrenze statt Ende der Viertelstunde
    const fromMs = startOfDay(slots[g0.a].slotMs) + g0.m0 * 60_000;
    const toMs = fromMs + ((g1.m0 + g1.span - g0.m0 + 1440) % 1440 || 1440) * 60_000;
    return clockRangeText({ fromMs, toMs, toNow: last }, t, (ms) => hm(minuteOfDay(ms)), nowMs);
  };

  /* Selection */
  const same = (p: Sel | null, q: Sel | null) => !!p && !!q && p.g0 === q.g0 && p.g1 === q.g1;
  const setSel = (a: number | null, b?: number) => {
    const next = a == null || a < 0 ? null : { g0: Math.min(a, b ?? a), g1: Math.max(a, b ?? a) };
    setSelState((prev) => (same(prev, next) || (!prev && !next) ? prev : next));
  };
  const setPin = (next: Sel | null) => {
    setPinState(next);
    setSelState(null);
  };

  /** Group under the pointer. Touch: wider ring, sticks to `keep` within slack, snaps over gaps. */
  const hit = (
    e: { clientX: number; clientY: number; pointerType?: string },
    keep = -1,
  ): number => {
    const svg = svgRef.current;
    if (!svg) return -1;
    const loose = coarse(e.pointerType ?? "");
    const r = svg.getBoundingClientRect();
    const x = e.clientX - (r.left + r.width / 2);
    const y = e.clientY - (r.top + r.height / 2);
    const d = Math.hypot(x, y) / (r.width / 540);
    if (d < R0 - (loose ? 60 : 34) || d > R0 + LEN + (loose ? 60 : 40)) return -1;
    const m = ((((Math.atan2(y, x) + Math.PI / 2) / (Math.PI * 2)) * 1440) % 1440 + 1440) % 1440;
    // Distance in minutes outside a group, 0 inside.
    const off = (q: number) => {
      const into = (m - groups[q].m0 + 1440) % 1440;
      return into < groups[q].span ? 0 : Math.min(into - groups[q].span, 1440 - into);
    };
    if (loose && keep >= 0 && keep < groups.length && off(keep) <= TOUCH_TOL_MIN / 2) return keep;
    let best = -1;
    let bestOff = loose ? TOUCH_TOL_MIN : 0;
    for (let q = 0; q < groups.length; q += 1) {
      const o = off(q);
      if (o === 0) return q;
      if (o < bestOff) {
        best = q;
        bestOff = o;
      }
    }
    return best;
  };

  /** Quarter mode: all quarters of the hour around group q. */
  const hourSel = (q: number): Sel => {
    if (mode !== "q") return { g0: q, g1: q };
    const h = Math.floor(groups[q].m0 / 60);
    let g0 = q;
    let g1 = q;
    while (g0 > 0 && Math.floor(groups[g0 - 1].m0 / 60) === h && g0 - 1 >= q - 3) g0 -= 1;
    while (g1 < groups.length - 1 && Math.floor(groups[g1 + 1].m0 / 60) === h && g1 + 1 <= q + 3) g1 += 1;
    return { g0, g1 };
  };

  const onPointerDown = (e: React.PointerEvent<HTMLElement>) => {
    const q = hit(e);
    if (q < 0) return;
    if (coarse(e.pointerType)) {
      touch.current.anchor = q;
      window.clearTimeout(touch.current.timer);
      touch.current.timer = window.setTimeout(() => {
        touch.current.hold = true;
        drag.current = { a: q, moved: false, last: q };
        setHolding(true);
        setSel(q, q);
      }, 350);
      return;
    }
    drag.current = { a: q, moved: false, last: q };
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      /* capture is optional */
    }
    setSel(q, q);
    e.preventDefault();
    e.currentTarget.focus({ preventScroll: true });
  };

  const onPointerMove = (e: React.PointerEvent<HTMLElement>) => {
    const q = hit(e, drag.current ? drag.current.last : -1);
    if (drag.current) {
      if (q >= 0) drag.current.last = q;
      if (q >= 0) {
        if (q !== drag.current.a) drag.current.moved = true;
        setSel(drag.current.a, q);
      }
      return;
    }
    if (e.pointerType === "mouse") setSel(q, q);
  };

  const onPointerUp = (e: React.PointerEvent<HTMLElement>) => {
    window.clearTimeout(touch.current.timer);
    if (drag.current) {
      const d = drag.current;
      const n = sel ?? { g0: d.a, g1: d.a };
      setPin(!d.moved && same(n, pin) ? null : n);
      drag.current = null;
      touch.current.hold = false;
      setHolding(false);
      kbAnchor.current = n.g0;
      touch.current.anchor = -1;
      return;
    }
    const anchor = touch.current.anchor;
    if (coarse(e.pointerType) && anchor >= 0 && hit(e, anchor) === anchor) {
      // Tap: whole hour in quarter mode, hold+drag stays precise.
      const n = hourSel(anchor);
      setPin(same(n, pin) ? null : n);
      kbAnchor.current = n.g0;
    }
    touch.current.anchor = -1;
  };

  const onPointerCancel = () => {
    window.clearTimeout(touch.current.timer);
    drag.current = null;
    touch.current.hold = false;
    touch.current.anchor = -1;
    setHolding(false);
    setSel(null);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLElement>) => {
    const last = groups.length - 1;
    if (last < 0) return;
    if (e.key === "Escape") {
      if (pin) {
        setPin(null);
        e.preventDefault();
      }
      return;
    }
    const step =
      e.key === "ArrowLeft" || e.key === "ArrowDown"
        ? -1
        : e.key === "ArrowRight" || e.key === "ArrowUp"
          ? 1
          : 0;
    let c = pin ? (kbAnchor.current === pin.g0 ? pin.g1 : pin.g0) : last;
    if (e.key === "Home") c = 0;
    else if (e.key === "End") c = last;
    else if (step) c = pin ? c + step : step < 0 ? last - 1 : last;
    else return;
    e.preventDefault();
    c = Math.max(0, Math.min(last, c));
    if (e.shiftKey && pin) {
      if (kbAnchor.current < 0) kbAnchor.current = pin.g0;
      setPin({ g0: Math.min(kbAnchor.current, c), g1: Math.max(kbAnchor.current, c) });
    } else {
      kbAnchor.current = c;
      setPin({ g0: c, g1: c });
    }
  };

  // Block page scroll while a touch hold drags across the dial.
  useEffect(() => {
    const el = dialRef.current;
    if (!el) return;
    const onTouchMove = (ev: TouchEvent) => {
      if (touch.current.hold && ev.cancelable) ev.preventDefault();
    };
    el.addEventListener("touchmove", onTouchMove, { passive: false });
    return () => el.removeEventListener("touchmove", onTouchMove);
  }, []);

  /* Rays */
  const max = useMemo(() => {
    let m = 1;
    for (const g of groups) {
      let s = 0;
      for (let x = g.a; x <= g.b; x += 1) s += slots[x].total;
      m = Math.max(m, s);
    }
    return m;
  }, [groups, slots]);

  const rays = useMemo(() => {
    const fine = mode === "h";
    const w = mode === "h" ? 23 : 5.5;
    return groups.map((g, x) => {
      let tt = 0;
      let bb = 0;
      for (let k = g.a; k <= g.b; k += 1) {
        tt += slots[k].total;
        bb += slots[k].blocked;
      }
      const have = g.b - g.a + 1;
      const full = g.span / 15;
      const lt = Math.max(9, (tt / max) * LEN);
      const lb = bb ? Math.max(2.5, Math.min(lt - 5, (bb / max) * LEN)) : 0;
      const bw = fine ? 5.5 : w;
      const parts: { deg: number }[] = [];
      for (let k = 0; k < (fine ? have : 1); k += 1) {
        const startMin = fine ? minuteOfDay(slots[g.a + k].slotMs) : g.m0;
        parts.push({ deg: ((startMin + (fine ? 7.5 : g.span / 2)) / 1440) * 360 });
      }
      return {
        key: `${g.m0}-${g.a}`,
        part: have < full,
        tt,
        blocked: lb ? bar(R0, R0 + lb, bw, 1) : "",
        allowed: bar(R0 + (lb ? lb + 2 : 0), R0 + lt, bw, 4),
        parts,
        yday: slots[g.b].slotMs < startOfDay(Date.now()),
        opacity: (0.72 + (0.28 * x) / Math.max(1, groups.length - 1)).toFixed(2),
        delay: Math.round((x * 800) / Math.max(1, groups.length)),
      };
    });
  }, [groups, slots, max, mode]);

  useEffect(() => {
    if (rays.length) {
      const id = window.setTimeout(() => {
        grown.current = true;
      }, 1600);
      return () => window.clearTimeout(id);
    }
  }, [rays.length]);

  const nowDeg = (minuteOfDay(nowMs) / 1440) * 360;
  const hand0 = pt(nowDeg, R0 - 22);
  const hand1 = pt(nowDeg, R0 + LEN + 12);

  const arc = useMemo(() => {
    if (!cur || !groups[cur.g1]) return null;
    const d0 = (groups[cur.g0].m0 / 1440) * 360;
    let m = 0;
    for (let x = cur.g0; x <= cur.g1; x += 1) m += groups[x].span;
    const sw = Math.min(359.9, (m / 1440) * 360);
    const d1 = d0 + sw;
    const big = sw > 180 ? 1 : 0;
    const ro = R0 + LEN + 5;
    const ri = R0 - 5;
    const p0 = pt(d0, ro);
    const p1 = pt(d1, ro);
    const p2 = pt(d1, ri);
    const p3 = pt(d0, ri);
    return {
      line: `M${fmt(p0)}A${ro} ${ro} 0 ${big} 1 ${fmt(p1)}`,
      wedge: `M${fmt(p0)}A${ro} ${ro} 0 ${big} 1 ${fmt(p1)}L${fmt(p2)}A${ri} ${ri} 0 ${big} 0 ${fmt(p3)}Z`,
    };
  }, [cur, groups]);

  /* Live dots */
  const lastLive = useRef<{ total?: number; blocked?: number }>({});
  const lastFlash = useRef(0);
  const lastSpark = useRef(0);
  useEffect(() => {
    const prev = lastLive.current;
    lastLive.current = { total: liveTotal, blocked: liveBlocked };
    if (prev.total == null || liveTotal == null || liveBlocked == null || prev.blocked == null) return;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (reduced || document.hidden) return;
    const blocks = Math.min(6, Math.max(0, liveBlocked - prev.blocked));
    const allowed = Math.min(8, Math.max(0, liveTotal - prev.total - (liveBlocked - prev.blocked)));
    const timers: number[] = [];
    // Spread over the poll gap so it reads as a stream.
    for (let i = 0; i < blocks; i += 1) timers.push(window.setTimeout(() => fire(true), (i * 4_200) / Math.max(1, blocks)));
    for (let i = 0; i < allowed; i += 1) timers.push(window.setTimeout(() => fire(false), (i * 4_500) / Math.max(1, allowed)));
    return () => timers.forEach((id) => window.clearTimeout(id));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [liveTotal, liveBlocked]);

  function fire(blk: boolean) {
    const gx = fxRef.current;
    if (!gx || document.hidden || gx.childNodes.length > 8) return;
    const now = Date.now();
    if (!blk && now - lastSpark.current < SPARK_GAP_MS) return;
    if (!blk) lastSpark.current = now;
    const ns = "http://www.w3.org/2000/svg";
    const a = (minuteOfDay(now) / 1440) * 360 + (Math.random() - 0.5) * 7;
    const from = pt(a, blk ? R0 + LEN + 46 : R0 + 20);
    const to = pt(a, blk ? R0 - 9 : R0 + LEN + 44);
    const dot = document.createElementNS(ns, "circle");
    dot.setAttribute("r", blk ? "3.5" : "2.5");
    dot.setAttribute("cx", from[0].toFixed(1));
    dot.setAttribute("cy", from[1].toFixed(1));
    dot.setAttribute("class", blk ? styles.fxIn : styles.fxOut);
    dot.style.setProperty("--tx", `${(to[0] - from[0]).toFixed(1)}px`);
    dot.style.setProperty("--ty", `${(to[1] - from[1]).toFixed(1)}px`);
    gx.appendChild(dot);
    window.setTimeout(() => dot.remove(), blk ? 460 : 1100);
    if (!blk) return;
    window.setTimeout(() => {
      if (!gx.isConnected) return;
      const imp = document.createElementNS(ns, "circle");
      imp.setAttribute("r", "4");
      imp.setAttribute("cx", to[0].toFixed(1));
      imp.setAttribute("cy", to[1].toFixed(1));
      imp.setAttribute("class", styles.fxImp);
      gx.appendChild(imp);
      window.setTimeout(() => imp.remove(), 520);
      const rim = rimRef.current;
      const n = Date.now();
      if (rim && n - lastFlash.current > FLASH_GAP_MS) {
        lastFlash.current = n;
        rim.classList.remove(styles.hit);
        void rim.getBBox();
        rim.classList.add(styles.hit);
      }
    }, 420);
  }

  /* Center */
  const pctBlocked = range && range.total ? (range.blocked / range.total) * 100 : 0;
  const pctCache = range && range.total ? Math.round((range.cached / range.total) * 100) : 0;
  const pinned = !!pin && !sel;
  const ticks: ReactNode[] = [];
  for (let x = 0; x < 24; x += 3) {
    const q0 = pt(x * 15, R0 + LEN + 7);
    const q1 = pt(x * 15, R0 + LEN + (x % 6 ? 11 : 14));
    const p = pt(x * 15, R0 + LEN + 27);
    ticks.push(
      <line key={`t${x}`} className={styles.hr} x1={q0[0]} y1={q0[1]} x2={q1[0]} y2={q1[1]} />,
    );
    if (x % 6 === 0) {
      ticks.push(
        <text key={`l${x}`} className={styles.hl} x={p[0]} y={p[1] + 5} textAnchor="middle">
          {String(x).padStart(2, "0")}
        </text>,
      );
    }
  }

  return (
    <figure
      ref={dialRef}
      className={styles.dial}
      data-pinned={pinned || undefined}
      data-holding={holding || undefined}
      tabIndex={0}
      role="slider"
      aria-label={ariaLabel}
      aria-valuemin={0}
      aria-valuemax={groups.length - 1}
      aria-valuenow={pin ? pin.g1 : groups.length - 1}
      aria-valuetext={label(pin ?? { g0: groups.length - 1, g1: groups.length - 1 })}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerCancel}
      onPointerLeave={(e) => {
        if (!drag.current && e.pointerType === "mouse") setSel(null);
      }}
      onContextMenu={(e) => {
        if (touch.current.hold || touch.current.anchor >= 0) e.preventDefault();
      }}
      onKeyDown={onKeyDown}
    >
      <div className={styles.glow} aria-hidden="true" />
      <svg
        ref={svgRef}
        viewBox="-10 -10 540 540"
        aria-hidden="true"
        className={cur ? styles.selecting : undefined}
      >
        <circle ref={rimRef} className={styles.rim} cx={C} cy={C} r={R0 - 9} />
        {arc && <path className={styles.wedge} d={arc.wedge} />}
        {rays.map((ray, x) => {
          const inSel = !!cur && x >= cur.g0 && x <= cur.g1;
          const cls = [
            styles.ray,
            grown.current ? "" : styles.grow,
            ray.part ? styles.part : "",
            ray.yday ? styles.yday : "",
            inSel ? styles.in : "",
          ]
            .filter(Boolean)
            .join(" ");
          return (
            <g
              key={ray.key}
              className={cls}
              style={{ "--o": ray.opacity, "--d": `${ray.delay}ms` } as React.CSSProperties}
            >
              {ray.parts.map((p, k) => (
                <g key={k} transform={`rotate(${p.deg.toFixed(2)} ${C} ${C})`}>
                  {ray.tt ? (
                    <>
                      {ray.blocked && <path className={styles.bb} d={ray.blocked} />}
                      <path className={styles.bt} d={ray.allowed} />
                    </>
                  ) : (
                    <circle className={styles.nil} cx={C} cy={C - R0 - 6} r={2.5} />
                  )}
                </g>
              ))}
            </g>
          );
        })}
        {ticks}
        {arc && <path className={styles.arc} d={arc.line} />}
        <line className={styles.hand} x1={hand0[0]} y1={hand0[1]} x2={hand1[0]} y2={hand1[1]} />
        <circle className={styles.handDot} cx={hand1[0]} cy={hand1[1]} r={4.5} />
        <g ref={fxRef} />
      </svg>
      <div className={styles.center} data-period={range ? "" : undefined} data-nil={range && !range.total ? "" : undefined}>
        <div className={styles.now}>{idle}</div>
        <div className={styles.per} aria-hidden={!range}>
          {range && cur && (
            <>
              <span className={styles.perRange}>{label(cur)}</span>
              <b className={styles.perN}>{nf.format(range.total)}</b>
              <span className={styles.perL}>
                {range.total ? t("clock.queries") : t("clock.noQueries")}
              </span>
              <span className={styles.perGrid}>
                <b>{nf.format(range.blocked)}</b>
                <span>
                  <i aria-hidden="true" />
                  {t("clock.blockedShare", { pct: nf1.format(pctBlocked) })}
                </span>
                <b>{pctCache}&thinsp;%</b>
                <span>{t("clock.fromCache")}</span>
                <b>{rangeMedianMs == null ? "…" : `${nf1.format(rangeMedianMs)} ms`}</b>
                <span>{t("clock.median")}</span>
              </span>
            </>
          )}
        </div>
      </div>
      <p className={styles.sr} role="status" aria-live="polite">
        {range && pin && pinned
          ? t("clock.srRange", {
              range: label(pin),
              total: range.total,
              blocked: range.blocked,
              cache: pctCache,
            })
          : ""}
      </p>
    </figure>
  );
}
