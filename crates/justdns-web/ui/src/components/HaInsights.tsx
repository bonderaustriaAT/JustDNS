import { useCallback, useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";

import { ClusterStats } from "./ClusterStats";
import { ConfirmDialog } from "./ConfirmDialog";
import {
  ApiError,
  api,
  type HaCoverage,
  type HaEvent,
  type HaInsights,
  type HaPeerLive,
  type HaStatus,
  type HaTestResult,
  type HaTestStep,
  type NotificationSettings,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./HaInsights.module.css";

const INSIGHTS_MS = 10_000;
const COVERAGE_MS = 5 * 60_000;
const SLOTS = 96;
const SKEW_WARN_MS = 5_000;
const SKEW_FAIL_MS = 60_000;
const AREAS = ["settings", "lists", "rules", "justport", "justzone", "devices", "schedules", "users", "certs"] as const;
const NO_OTHER_NODE = "no other node is reachable";
const DRILL_RUNNING = "a drill is already running";
const PEER_TOO_OLD = "node runs an older version without this feature";

type T = ReturnType<typeof useI18n>["t"];
type CheckState = "ok" | "warn" | "fail" | "skip" | "info";

export interface Check {
  id: string;
  state: CheckState;
  label: string;
  detail: string;
}

/** Host einer Node-Adresse. */
export function hostOf(url?: string): string {
  if (!url) return "";
  const rest = url.includes("://") ? url.split("://")[1] : url;
  return rest.replace(/\/.*$/, "");
}

/** Anzeigename je Node-ID. */
export function nodeNamer(status: HaStatus, t: T) {
  const full = new Map<string, string>();
  full.set(status.nodeId, hostOf(status.selfUrl));
  for (const peer of status.peers) {
    if (peer.peerNodeId) full.set(peer.peerNodeId, hostOf(peer.url));
  }
  const bare = (host: string) => host.replace(/:\d+$/, "");
  const counts = new Map<string, number>();
  for (const host of full.values()) counts.set(bare(host), (counts.get(bare(host)) ?? 0) + 1);
  return (id: string) => {
    const host = full.get(id);
    if (!host) return id === status.nodeId ? t("cluster.thisNode") : id.slice(0, 8);
    return counts.get(bare(host)) === 1 ? bare(host) : host;
  };
}

/** Dauer kurz und lesbar. */
export function formatDuration(ms: number, t: T): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return t("ha.dx.dur.s", { n: s });
  const m = Math.round(s / 60);
  if (m < 60) return t("ha.dx.dur.m", { n: m });
  const h = Math.floor(m / 60);
  if (h < 48) return t("ha.dx.dur.h", { n: h });
  return t("ha.dx.dur.d", { n: Math.floor(h / 24) });
}

function formatSkew(ms: number, locale: string): string {
  const sign = ms > 0 ? "+" : ms < 0 ? "−" : "±";
  const value = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(Math.abs(ms) / 1000);
  return `${sign}${value} s`;
}

function shortHash(values: string[]): string {
  let h = 0x811c9dc5;
  for (const ch of values.join("|")) {
    h ^= ch.charCodeAt(0);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h.toString(16).padStart(8, "0").slice(0, 4);
}

/** Einblick und Ausfallschutz laden und frisch halten. */
export function useHaInsights(enabled: boolean) {
  const [insights, setInsights] = useState<HaInsights | null>(null);
  const [coverage, setCoverage] = useState<HaCoverage | null>(null);
  const [failed, setFailed] = useState(false);
  const [coverageFailed, setCoverageFailed] = useState(false);
  // Server-Uhr minus Browser-Uhr
  const [clockOffset, setClockOffset] = useState(0);

  const reload = useCallback(async (signal?: AbortSignal) => {
    try {
      const data = await api.haInsights(signal);
      setInsights(data);
      setClockOffset(data.nowMs - Date.now());
      setFailed(false);
    } catch {
      if (!signal?.aborted) setFailed(true);
    }
  }, []);

  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    reload(controller.signal);
    const timer = setInterval(() => reload(controller.signal), INSIGHTS_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [enabled, reload]);

  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    const load = () =>
      api
        .haCoverage(24, controller.signal)
        .then((data) => {
          setCoverage(data);
          setCoverageFailed(false);
        })
        .catch(() => {
          if (!controller.signal.aborted) setCoverageFailed(true);
        });
    load();
    const timer = setInterval(load, COVERAGE_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [enabled]);

  return { insights, coverage, failed, coverageFailed, clockOffset, reload };
}

/** Summe ok/alle über aktuelle Peers. */
function slotTotals(status: HaStatus, insights: HaInsights | null): { ok: number; all: number } {
  let ok = 0;
  let all = 0;
  for (const peer of status.peers) {
    if (!peer.peerNodeId) continue;
    for (const slot of insights?.slots[peer.peerNodeId] ?? []) {
      ok += slot.ok;
      all += slot.ok + slot.fail;
    }
  }
  return { ok, all };
}

function peerOk(status: HaStatus, peerId?: string): boolean {
  const peer = status.peers.find((p) => p.peerNodeId === peerId);
  if (!peer || peer.lastError || peer.lastSyncMs == null) return false;
  return Date.now() - peer.lastSyncMs < Math.max(status.intervalSecs * 3, 60) * 1000;
}

/** Prüfpunkte aus Status, Einblick und Ausfallschutz. */
export function buildChecks(
  status: HaStatus,
  insights: HaInsights | null,
  coverage: HaCoverage | null,
  t: T,
  locale: string,
): Check[] {
  const name = nodeNamer(status, t);
  const checks: Check[] = [];
  const peerIds = status.peers.map((p) => p.peerNodeId).filter((id): id is string => !!id);

  const down = peerIds.filter((id) => !peerOk(status, id));
  checks.push({
    id: "reach",
    state: down.length ? "fail" : "ok",
    label: t("ha.dx.check.reach"),
    detail: down.length
      ? t("ha.dx.check.reachFail", { names: down.map(name).join(", ") })
      : t("ha.dx.check.reachOk", { n: peerIds.length + 1 }),
  });

  const { ok, all } = slotTotals(status, insights);
  const rate = all ? ok / all : null;
  checks.push({
    id: "punctual",
    state: rate == null ? "skip" : rate >= 0.99 ? "ok" : rate >= 0.9 ? "warn" : "fail",
    label: t("ha.dx.check.punctual"),
    detail:
      rate == null
        ? t("ha.dx.check.punctualNone")
        : t("ha.dx.check.punctualDetail", {
            pct: new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 1 }).format(rate),
          }),
  });

  const versions = new Map<string, string[]>();
  const add = (version: string | undefined, id: string) => {
    if (!version) return;
    versions.set(version, [...(versions.get(version) ?? []), name(id)]);
  };
  add(status.version, status.nodeId);
  for (const peer of status.peers) if (peer.peerNodeId) add(peer.peerVersion, peer.peerNodeId);
  checks.push({
    id: "versions",
    state: versions.size > 1 ? "warn" : "ok",
    label: t("ha.dx.check.versions"),
    detail:
      versions.size > 1
        ? t("ha.dx.check.versionsWarn", {
            list: [...versions].map(([v, nodes]) => `${nodes.join(", ")}: ${v}`).join("; "),
          })
        : t("ha.dx.check.versionsOk", { v: status.version }),
  });

  const live = insights?.peers ?? {};
  const skews = peerIds
    .map((id) => ({ id, skew: live[id]?.clockSkewMs }))
    .filter((x): x is { id: string; skew: number } => x.skew != null);
  const worstSkew = skews.reduce((max, x) => Math.max(max, Math.abs(x.skew)), 0);
  const skewed = skews.filter((x) => Math.abs(x.skew) >= SKEW_WARN_MS);
  checks.push({
    id: "clock",
    state: !skews.length ? "skip" : worstSkew >= SKEW_FAIL_MS ? "fail" : skewed.length ? "warn" : "ok",
    label: t("ha.dx.check.clock"),
    detail: !skews.length
      ? t("ha.dx.check.clockUnknown")
      : skewed.length
        ? t("ha.dx.check.clockWarn", {
            list: skewed.map((x) => `${name(x.id)} ${formatSkew(x.skew, locale)}`).join(", "),
          })
        : t("ha.dx.check.clockOk"),
  });

  const own = insights?.own.checksums;
  const diffAreas = new Set<string>();
  let compared = 0;
  if (own) {
    for (const id of peerIds) {
      const theirs = live[id]?.checksums;
      if (!theirs) continue;
      compared += 1;
      for (const area of AREAS) {
        if ((own[area]?.hash ?? "") !== (theirs[area]?.hash ?? "")) diffAreas.add(area);
      }
    }
  }
  checks.push({
    id: "config",
    state: !compared ? "skip" : diffAreas.size ? "warn" : "ok",
    label: t("ha.dx.check.config"),
    detail: !compared
      ? t("ha.dx.check.configUnknown")
      : diffAreas.size
        ? t("ha.dx.check.configWarn", {
            areas: [...diffAreas].map((a) => t(`ha.dx.area.${a}` as MessageKey)).join(", "),
          })
        : t("ha.dx.check.configOk"),
  });

  const missing: string[] = [];
  const noRc: string[] = [];
  const wantsRc = status.version.includes("-rc");
  const updaters: [string, { present: boolean; rc: boolean } | undefined][] = [
    [status.nodeId, insights?.own.updater],
    ...peerIds.map((id) => [id, live[id]?.updater] as [string, { present: boolean; rc: boolean } | undefined]),
  ];
  let known = 0;
  for (const [id, updater] of updaters) {
    if (!updater) continue;
    known += 1;
    if (!updater.present) missing.push(name(id));
    else if (wantsRc && !updater.rc) noRc.push(name(id));
  }
  checks.push({
    id: "updater",
    state: !known ? "skip" : missing.length || noRc.length ? "warn" : "ok",
    label: t("ha.dx.check.updater"),
    detail: !known
      ? t("ha.dx.check.updaterUnknown")
      : missing.length
        ? t("ha.dx.check.updaterMissing", { names: missing.join(", ") })
        : noRc.length
          ? t("ha.dx.check.updaterNoRc", { names: noRc.join(", ") })
          : t("ha.dx.check.updaterOk"),
  });

  const single = coverage ? coverage.total - coverage.protected : 0;
  checks.push({
    id: "failover",
    // Geräte nehmen die erste DNS-Adresse, wechseln nur bei Ausfall: kein Befund
    state: !coverage || !coverage.total ? "skip" : single ? "info" : "ok",
    label: t("ha.dx.check.failover"),
    detail:
      !coverage || !coverage.total
        ? t("ha.dx.check.failoverNone")
        : single
          ? t("ha.dx.check.failoverInfo", { n: single, total: coverage.total })
          : t("ha.dx.check.failoverOk", { n: coverage.total }),
  });

  return checks;
}

const STATE_RANK: Record<CheckState, number> = { fail: 3, warn: 2, ok: 1, info: 0, skip: 0 };

function Verdict({ checks, pending }: { checks: Check[]; pending: boolean }) {
  const { t } = useI18n();
  const worst = checks.reduce<CheckState>(
    (acc, c) => (STATE_RANK[c.state] > STATE_RANK[acc] ? c.state : acc),
    "ok",
  );
  const flagged = checks.filter((c) => c.state === "warn" || c.state === "fail").length;
  const found = worst === "fail" ? "fail" : worst === "warn" ? "warn" : "ok";
  // Ohne Daten kein grünes Urteil
  const verdict = pending && found === "ok" ? "pending" : found;
  return (
    <section className={styles.verdict} data-state={verdict}>
      <div className={styles.verdictHead}>
        <span className={styles.verdictDot} aria-hidden="true" />
        <div>
          <p className={styles.verdictTitle}>{t(`ha.dx.verdict.${verdict}` as MessageKey)}</p>
          <p className={styles.verdictSub}>
            {flagged
              ? t("ha.dx.verdict.flagged", { n: flagged })
              : verdict === "pending"
                ? t("ha.dx.verdict.pendingSub")
                : t("ha.dx.verdict.clean")}
          </p>
        </div>
      </div>
      <ul className={styles.checks}>
        {checks.map((check) => (
          <li key={check.id} data-state={check.state}>
            <i aria-hidden="true" />
            <span className={styles.checkLabel}>{check.label}</span>
            <span className={styles.checkDetail}>{check.detail}</span>
            <span className={styles.sr}>{t(`ha.dx.state.${check.state}` as MessageKey)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Kpis({
  status,
  insights,
  coverage,
}: {
  status: HaStatus;
  insights: HaInsights | null;
  coverage: HaCoverage | null;
}) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const nf = new Intl.NumberFormat(locale);
  const up = 1 + status.peers.filter((p) => peerOk(status, p.peerNodeId)).length;
  const nodes = status.peers.length + 1;

  const { ok, all } = slotTotals(status, insights);

  const now = insights?.nowMs ?? Date.now();
  let gap: { ms: number; id: string; open: boolean } | null = null;
  for (const event of insights?.events ?? []) {
    if (event.kind === "syncRestored" && event.valueMs && now - event.atMs < 86_400_000) {
      if (!gap || event.valueMs > gap.ms) gap = { ms: event.valueMs, id: event.nodeId, open: false };
    }
  }
  for (const [id, live] of Object.entries(insights?.peers ?? {})) {
    if (live.failingSinceMs != null) {
      const ms = now - live.failingSinceMs;
      if (!gap || ms > gap.ms) gap = { ms, id, open: true };
    }
  }

  return (
    <div className={styles.kpis}>
      <section className={styles.kpi}>
        <span className={styles.k}>{t("ha.dx.kpi.nodes")}</span>
        <span className={styles.num} data-tone={up < nodes ? "bad" : undefined}>
          {t("ha.dx.kpi.of", { a: up, b: nodes })}
        </span>
        <small>{t("ha.dx.kpi.nodesSub")}</small>
      </section>
      <section className={styles.kpi}>
        <span className={styles.k}>{t("ha.dx.kpi.punctual")}</span>
        <span className={styles.num} data-tone={all && ok / all < 0.99 ? "warn" : undefined}>
          {all
            ? new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 1 }).format(ok / all)
            : t("ha.dx.none")}
        </span>
        <small>{t("ha.dx.kpi.punctualSub", { ok: nf.format(ok), all: nf.format(all) })}</small>
      </section>
      <section className={styles.kpi}>
        <span className={styles.k}>{t("ha.dx.kpi.gap")}</span>
        <span className={styles.num} data-tone={gap?.open ? "bad" : undefined}>
          {gap ? formatDuration(gap.ms, t) : t("ha.dx.none")}
        </span>
        <small>
          {gap
            ? gap.open
              ? t("ha.dx.kpi.gapOpen", { node: name(gap.id) })
              : name(gap.id)
            : t("ha.dx.kpi.gapNone")}
        </small>
      </section>
      <section className={styles.kpi}>
        <span className={styles.k}>{t("ha.dx.kpi.coverage")}</span>
        <span
          className={styles.num}
        >
          {coverage && coverage.total
            ? t("ha.dx.kpi.of", { a: nf.format(coverage.protected), b: nf.format(coverage.total) })
            : t("ha.dx.none")}
        </span>
        <small>{t("ha.dx.kpi.coverageSub")}</small>
      </section>
    </div>
  );
}

const MARK_KINDS = new Set(["versionChanged", "nodeAdded", "nodeRemoved", "drillStarted", "syncFailed"]);

function Timeline({ status, insights }: { status: HaStatus; insights: HaInsights }) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const slotMs = insights.slotMs;
  const last = Math.floor(insights.nowMs / slotMs) * slotMs;
  const first = last - (SLOTS - 1) * slotMs;
  const span = SLOTS * slotMs;
  const time = (ms: number) =>
    new Date(ms).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  const peers = status.peers.filter((p) => p.peerNodeId);
  const marks = insights.events.filter((e) => MARK_KINDS.has(e.kind) && e.atMs >= first);

  return (
    <section className={styles.card}>
      <div className={styles.cardHead}>
        <h3 className={styles.k}>{t("ha.dx.timeline.title")}</h3>
        <span className={styles.legend}>
          <span><i data-cell="ok" />{t("ha.dx.timeline.ok")}</span>
          <span><i data-cell="late" />{t("ha.dx.timeline.late")}</span>
          <span><i data-cell="fail" />{t("ha.dx.timeline.fail")}</span>
          <span><i data-cell="none" />{t("ha.dx.timeline.none")}</span>
        </span>
      </div>
      {peers.length === 0 ? (
        <p className={styles.muted}>{t("ha.dx.timeline.empty")}</p>
      ) : (
        <div className={styles.timeline}>
          {peers.map((peer) => {
            const id = peer.peerNodeId as string;
            const rowSlots = (insights.slots[id] ?? []).filter((s) => s.startMs >= first);
            const bySlot = new Map(rowSlots.map((s) => [s.startMs, s]));
            const rowOk = rowSlots.reduce((n, s) => n + s.ok, 0);
            const rowFail = rowSlots.reduce((n, s) => n + s.fail, 0);
            return (
              <div key={id} className={styles.tlRow}>
                <span className={styles.tlName}>{name(id)}</span>
                <div className={styles.cells} role="img" aria-label={t("ha.dx.timeline.rowAria", { node: name(id), ok: rowOk, fail: rowFail })}>
                  {Array.from({ length: SLOTS }, (_, i) => {
                    const start = first + i * slotMs;
                    const slot = bySlot.get(start);
                    const cell = !slot ? "none" : slot.fail === 0 ? "ok" : slot.ok === 0 ? "fail" : "late";
                    return (
                      <i
                        key={start}
                        data-cell={cell}
                        title={
                          slot
                            ? t("ha.dx.timeline.cell", { time: time(start), ok: slot.ok, fail: slot.fail })
                            : time(start)
                        }
                      />
                    );
                  })}
                </div>
              </div>
            );
          })}
          {marks.length > 0 && (
            <div className={styles.tlRow}>
              <span className={styles.tlName}>{t("ha.dx.timeline.marks")}</span>
              <div className={styles.marks}>
                {marks.map((event) => (
                  <span
                    key={`${event.atMs}-${event.kind}-${event.nodeId}`}
                    style={{ insetInlineStart: `${((event.atMs - first) / span) * 100}%` }}
                    data-kind={event.kind}
                    title={`${time(event.atMs)} ${name(event.nodeId)}: ${eventText(event, t, locale)}`}
                  />
                ))}
              </div>
            </div>
          )}
          <div className={styles.tlRow}>
            <span aria-hidden="true" />
            <div className={styles.axis}>
              <span>{time(first)}</span>
              <span>{time(first + span / 4)}</span>
              <span>{time(first + span / 2)}</span>
              <span>{time(first + (span * 3) / 4)}</span>
              <span>{t("ha.dx.timeline.now")}</span>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function CoverageCard({
  status,
  coverage,
  failed,
}: {
  status: HaStatus;
  coverage: HaCoverage | null;
  failed: boolean;
}) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const nf = new Intl.NumberFormat(locale);
  const [showAll, setShowAll] = useState(false);
  const single = (coverage?.devices ?? []).filter((d) => Object.keys(d.nodes).length < 2);
  const byNode = new Map<string, number>();
  for (const device of single) {
    const id = Object.keys(device.nodes)[0];
    byNode.set(id, (byNode.get(id) ?? 0) + 1);
  }
  const shown = showAll ? single : single.slice(0, 6);
  return (
    <section className={styles.card}>
      <div className={styles.cardHead}>
        <h3 className={styles.k}>{t("ha.dx.coverage.title")}</h3>
        <span className={styles.faint}>{t("ha.dx.coverage.window")}</span>
      </div>
      {!coverage ? (
        <p className={styles.muted}>{failed ? t("ha.dx.coverage.failed") : t("ha.dx.loading")}</p>
      ) : !coverage.total ? (
        <p className={styles.muted}>{t("ha.dx.coverage.empty")}</p>
      ) : single.length === 0 ? (
        <p className={styles.good}>{t("ha.dx.coverage.allGood", { n: nf.format(coverage.total) })}</p>
      ) : (
        <>
          <div className={styles.note}>
            {[...byNode].map(([id, n]) => (
              <p key={id}>
                <b>{t("ha.dx.coverage.risk", { n: nf.format(n), node: name(id) })}</b>
              </p>
            ))}
            <p>{t("ha.dx.coverage.riskHint")}</p>
          </div>
          <table className={styles.table}>
            <thead>
              <tr>
                <th>{t("ha.dx.coverage.device")}</th>
                <th>{t("ha.dx.coverage.node")}</th>
                <th className={styles.numCol}>{t("ha.dx.coverage.queries")}</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((device) => (
                <tr key={device.client}>
                  <td>
                    {device.name ? (
                      <>
                        {device.name} <span className={styles.mono}>{device.client}</span>
                      </>
                    ) : (
                      <span className={styles.mono}>{device.client}</span>
                    )}
                  </td>
                  <td>{Object.keys(device.nodes).map(name).join(", ")}</td>
                  <td className={styles.numCol}>{nf.format(device.total)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {single.length > shown.length && (
            <button type="button" className={styles.link} onClick={() => setShowAll(true)}>
              {t("ha.dx.coverage.showAll", { n: single.length })}
            </button>
          )}
        </>
      )}
    </section>
  );
}

function ConfigCompare({ status, insights }: { status: HaStatus; insights: HaInsights }) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const nf = new Intl.NumberFormat(locale);
  const columns: { id: string; sums?: Record<string, { hash: string; count: number }> }[] = [
    { id: status.nodeId, sums: insights.own.checksums },
    ...status.peers
      .filter((p) => p.peerNodeId)
      .map((p) => ({ id: p.peerNodeId as string, sums: insights.peers[p.peerNodeId as string]?.checksums })),
  ];
  const own = insights.own.checksums;
  const areas = AREAS.filter((area) => columns.some((c) => c.sums?.[area]));
  const anyDiff = columns.some(
    (c) => c.sums && areas.some((area) => (c.sums?.[area]?.hash ?? "") !== (own[area]?.hash ?? "")),
  );
  return (
    <section className={styles.card}>
      <h3 className={styles.k}>{t("ha.dx.config.title")}</h3>
      <div className={styles.tableWrap}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th>{t("ha.dx.config.area")}</th>
              {columns.map((c) => (
                <th key={c.id}>{name(c.id)}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {areas.map((area) => (
              <tr key={area}>
                <td>{t(`ha.dx.area.${area}` as MessageKey)}</td>
                {columns.map((c) => {
                  const sum = c.sums?.[area];
                  const same = (sum?.hash ?? "") === (own[area]?.hash ?? "");
                  return (
                    <td key={c.id} data-state={!c.sums ? "skip" : same ? "ok" : "warn"}>
                      {!c.sums ? t("ha.dx.unknown") : nf.format(sum?.count ?? 0)}
                    </td>
                  );
                })}
              </tr>
            ))}
            <tr>
              <td>{t("ha.dx.config.checksum")}</td>
              {columns.map((c) => {
                const hash = c.sums ? shortHash(areas.map((a) => c.sums?.[a]?.hash ?? "")) : null;
                const ownHash = shortHash(areas.map((a) => own[a]?.hash ?? ""));
                return (
                  <td
                    key={c.id}
                    className={styles.mono}
                    data-state={!hash ? "skip" : hash === ownHash ? "ok" : "warn"}
                  >
                    {hash ?? t("ha.dx.unknown")}
                  </td>
                );
              })}
            </tr>
          </tbody>
        </table>
      </div>
      <p className={styles.faint}>{anyDiff ? t("ha.dx.config.diff") : t("ha.dx.config.same")}</p>
    </section>
  );
}

export function eventText(event: HaEvent, t: T, locale: string): string {
  const d = event.valueMs != null ? formatDuration(Math.abs(event.valueMs), t) : "";
  switch (event.kind) {
    case "syncFailed":
      return t("ha.dx.ev.syncFailed");
    case "syncRestored":
      return t("ha.dx.ev.syncRestored", { d });
    case "versionChanged":
      return t("ha.dx.ev.versionChanged", { detail: event.detail ?? "" });
    case "clockSkew":
      return t("ha.dx.ev.clockSkew", { d: formatSkew(event.valueMs ?? 0, locale) });
    case "nodeAdded":
      return t("ha.dx.ev.nodeAdded");
    case "nodeRemoved":
      return t("ha.dx.ev.nodeRemoved");
    case "drillStarted":
      return t("ha.dx.ev.drillStarted", { d });
    case "drillEnded":
      return t("ha.dx.ev.drillEnded");
    default:
      return event.kind;
  }
}

const EVENT_TONE: Record<string, string> = {
  syncFailed: "fail",
  clockSkew: "warn",
  drillStarted: "warn",
  nodeRemoved: "warn",
  syncRestored: "ok",
};

function Events({ status, insights }: { status: HaStatus; insights: HaInsights }) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const [all, setAll] = useState(false);
  const events = all ? insights.events : insights.events.slice(0, 8);
  const when = (ms: number) => {
    const date = new Date(ms);
    const today = new Date().toDateString() === date.toDateString();
    return today
      ? date.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })
      : date.toLocaleDateString(locale, { day: "2-digit", month: "2-digit" }) +
          " " +
          date.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  };
  return (
    <section className={styles.card}>
      <h3 className={styles.k}>{t("ha.dx.events.title")}</h3>
      {events.length === 0 ? (
        <p className={styles.muted}>{t("ha.dx.events.empty")}</p>
      ) : (
        <ol className={styles.events}>
          {events.map((event) => (
            <li key={`${event.atMs}-${event.kind}-${event.nodeId}`} data-tone={EVENT_TONE[event.kind]}>
              <time dateTime={new Date(event.atMs).toISOString()}>{when(event.atMs)}</time>
              <i aria-hidden="true" />
              <span>
                <b>{name(event.nodeId)}</b> {eventText(event, t, locale)}
                {event.kind === "syncFailed" && event.detail ? (
                  <span className={styles.mono}> {event.detail}</span>
                ) : null}
              </span>
            </li>
          ))}
        </ol>
      )}
      {!all && insights.events.length > events.length && (
        <button type="button" className={styles.link} onClick={() => setAll(true)}>
          {t("ha.dx.events.more", { n: insights.events.length })}
        </button>
      )}
    </section>
  );
}

function updaterText(updater: HaPeerLive["updater"], t: T): { text: string; state: CheckState } {
  if (!updater) return { text: t("ha.dx.unknown"), state: "skip" };
  if (!updater.present) return { text: t("ha.dx.updater.missing"), state: "warn" };
  if (!updater.rc) return { text: t("ha.dx.updater.noRc"), state: "ok" };
  return { text: t("ha.dx.updater.ready"), state: "ok" };
}

function Links({ status, insights }: { status: HaStatus; insights: HaInsights }) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const nf = new Intl.NumberFormat(locale);
  const own = updaterText(insights.own.updater, t);
  return (
    <section className={styles.card}>
      <h3 className={styles.k}>{t("ha.dx.links.title")}</h3>
      <div className={styles.tableWrap}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th>{t("ha.dx.links.node")}</th>
              <th>{t("ha.dx.links.duration")}</th>
              <th>{t("ha.dx.links.clock")}</th>
              <th>{t("ha.dx.links.uptime")}</th>
              <th>{t("ha.dx.links.updater")}</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td>{name(status.nodeId)}</td>
              <td data-state="skip">{t("ha.dx.links.self")}</td>
              <td data-state="skip">{t("ha.dx.links.reference")}</td>
              <td>{formatDuration(insights.nowMs - insights.own.startedMs, t)}</td>
              <td data-state={own.state}>{own.text}</td>
            </tr>
            {status.peers
              .filter((p) => p.peerNodeId)
              .map((peer) => {
                const id = peer.peerNodeId as string;
                const live = insights.peers[id] ?? {};
                const failing = live.failingSinceMs != null;
                const skew = live.clockSkewMs;
                const upd = updaterText(live.updater, t);
                return (
                  <tr key={id}>
                    <td>{name(id)}</td>
                    <td data-state={failing ? "fail" : live.durationMs == null ? "skip" : live.durationMs > 5_000 ? "warn" : "ok"}>
                      {failing
                        ? t("ha.dx.links.down")
                        : live.durationMs == null
                          ? t("ha.dx.unknown")
                          : `${nf.format(live.durationMs)} ms`}
                    </td>
                    <td
                      data-state={
                        skew == null
                          ? "skip"
                          : Math.abs(skew) >= SKEW_FAIL_MS
                            ? "fail"
                            : Math.abs(skew) >= SKEW_WARN_MS
                              ? "warn"
                              : "ok"
                      }
                    >
                      {skew == null ? t("ha.dx.unknown") : formatSkew(skew, locale)}
                    </td>
                    <td>
                      {live.startedMs != null
                        ? formatDuration(insights.nowMs - live.startedMs, t)
                        : t("ha.dx.unknown")}
                    </td>
                    <td data-state={upd.state}>{upd.text}</td>
                  </tr>
                );
              })}
          </tbody>
        </table>
      </div>
      <p className={styles.faint}>{t("ha.dx.links.note")}</p>
    </section>
  );
}

/** Reiter "Verlauf & Diagnose". */
export function DiagnoseTab({
  status,
  insights,
  coverage,
  failed,
  coverageFailed,
}: {
  status: HaStatus;
  insights: HaInsights | null;
  coverage: HaCoverage | null;
  failed: boolean;
  coverageFailed: boolean;
}) {
  const { t, locale } = useI18n();
  const checks = useMemo(
    () => buildChecks(status, insights, coverage, t, locale),
    [status, insights, coverage, t, locale],
  );
  return (
    <div className={styles.stack}>
      {failed && !insights && <p className={styles.banner}>{t("ha.dx.loadFailed")}</p>}
      <Verdict checks={checks} pending={!insights} />
      <Kpis status={status} insights={insights} coverage={coverage} />
      {insights && <Timeline status={status} insights={insights} />}
      <ClusterStats />
      <div className={styles.row2}>
        <CoverageCard status={status} coverage={coverage} failed={coverageFailed} />
        {insights && <ConfigCompare status={status} insights={insights} />}
      </div>
      {insights && (
        <div className={styles.row2}>
          <Links status={status} insights={insights} />
          <Events status={status} insights={insights} />
        </div>
      )}
    </div>
  );
}

// Werkzeuge

function stepText(step: HaTestStep, t: T, locale: string): string {
  if (step.state === "ok") {
    if (step.id === "auth" && step.detail) return t("ha.tool.test.okVersion", { v: step.detail });
    if (step.id === "clock" && step.detail) return formatSkew(Number(step.detail), locale);
    if (step.id === "dns" && step.detail) return step.detail;
    if (step.id === "address" && step.detail) return step.detail;
    return t("ha.tool.test.ok");
  }
  if (step.state === "skip" && !step.code) return t("ha.tool.test.skipped");
  if (step.code === "skew") {
    return step.detail
      ? t("ha.tool.test.code.skew", { s: formatSkew(Number(step.detail), locale) })
      : t("ha.tool.test.code.skewRejected");
  }
  if (step.code?.startsWith("status")) {
    return t("ha.tool.test.code.status", { code: step.code.slice(6) });
  }
  const key = `ha.tool.test.code.${step.code}` as MessageKey;
  const text = t(key, { detail: step.detail ?? "" });
  return text === key ? (step.detail ?? step.code ?? "") : text;
}

function TestTool({ status }: { status: HaStatus }) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const peers = status.peers.filter((p) => p.peerNodeId);
  const [target, setTarget] = useState<string>(peers[0]?.peerNodeId ?? "custom");
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<HaTestResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function run(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(
        await api.haTest(target === "custom" ? { url: url.trim() } : { nodeId: target }),
      );
    } catch (err) {
      setError(err instanceof Error && err.message ? err.message : t("ha.actionFailed"));
    } finally {
      setBusy(false);
    }
  }

  const failedStep = result?.steps.find((s) => s.state === "fail");
  const warnStep = result?.steps.find((s) => s.state === "warn");
  return (
    <section className={styles.tool}>
      <h3 className={styles.toolTitle}>{t("ha.tool.test.title")}</h3>
      <p className={styles.toolDesc}>{t("ha.tool.test.desc")}</p>
      <form className={styles.toolForm} onSubmit={run}>
        <label className={styles.field}>
          <span>{t("ha.tool.target")}</span>
          <select className={styles.select} value={target} onChange={(e) => setTarget(e.target.value)}>
            {peers.map((p) => (
              <option key={p.peerNodeId} value={p.peerNodeId}>
                {name(p.peerNodeId as string)}
              </option>
            ))}
            <option value="custom">{t("ha.tool.test.custom")}</option>
          </select>
        </label>
        {target === "custom" && (
          <label className={styles.field}>
            <span>{t("ha.tool.test.url")}</span>
            <input
              className={styles.input}
              type="url"
              inputMode="url"
              required
              value={url}
              placeholder={t("ha.connect.urlPlaceholder")}
              onChange={(e) => setUrl(e.target.value)}
            />
          </label>
        )}
        <button className={styles.primary} type="submit" disabled={busy}>
          {busy ? t("ha.tool.test.running") : t("ha.tool.test.start")}
        </button>
      </form>
      {error && <p className={styles.error}>{error}</p>}
      {result && (
        <div className={styles.result} aria-live="polite">
          <p className={styles.resultHead} data-state={failedStep ? "fail" : warnStep ? "warn" : "ok"}>
            {failedStep
              ? t("ha.tool.test.failedAt", { step: t(`ha.tool.test.step.${failedStep.id}` as MessageKey) })
              : warnStep
                ? t("ha.tool.test.warnAt", { step: t(`ha.tool.test.step.${warnStep.id}` as MessageKey) })
                : t("ha.tool.test.allOk")}
          </p>
          <ol className={styles.testSteps}>
            {result.steps.map((step) => (
              <li key={step.id} data-state={step.state}>
                <i aria-hidden="true" />
                <span className={styles.stepName}>{t(`ha.tool.test.step.${step.id}` as MessageKey)}</span>
                <span className={styles.stepText}>{stepText(step, t, locale)}</span>
                {step.ms != null && <span className={styles.stepMs}>{step.ms} ms</span>}
              </li>
            ))}
          </ol>
        </div>
      )}
    </section>
  );
}

const DRILL_SECONDS = [30, 60, 120] as const;

function DrillTool({
  status,
  insights,
  clockOffset,
  reload,
}: {
  status: HaStatus;
  insights: HaInsights | null;
  clockOffset: number;
  reload: () => Promise<void>;
}) {
  const { t, locale } = useI18n();
  const name = nodeNamer(status, t);
  const nf = new Intl.NumberFormat(locale);
  const nodes = [status.nodeId, ...status.peers.map((p) => p.peerNodeId).filter((id): id is string => !!id)];
  const [node, setNode] = useState(nodes[1] ?? nodes[0]);
  const [seconds, setSeconds] = useState<number>(60);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Server-Zeit
  const serverNow = () => Date.now() + clockOffset;
  const [now, setNow] = useState(serverNow);
  const drill = insights?.drill;
  const active = !!drill?.active && drill.untilMs > now;
  const drainedUntil = insights?.own.drainingUntilMs;
  const drainedHere = !active && drainedUntil != null && drainedUntil > now;
  const ticking = active || drainedHere;

  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now() + clockOffset);
    const timer = setInterval(() => setNow(Date.now() + clockOffset), 1000);
    return () => clearInterval(timer);
  }, [ticking, clockOffset]);

  const failText = (err: unknown) => {
    if (err instanceof ApiError) {
      if (err.message.includes(NO_OTHER_NODE)) return t("ha.tool.drill.noOther");
      if (err.message.includes(DRILL_RUNNING)) return t("ha.tool.drill.busy");
      if (err.message.includes(PEER_TOO_OLD)) return t("ha.tool.drill.tooOld");
    }
    return err instanceof Error && err.message ? err.message : t("ha.actionFailed");
  };

  async function start() {
    setBusy(true);
    setError(null);
    try {
      await api.haDrillStart(node, seconds);
      setConfirm(false);
      setNow(serverNow());
      await reload();
    } catch (err) {
      setError(failText(err));
    } finally {
      setBusy(false);
    }
  }

  async function stop() {
    setBusy(true);
    setError(null);
    try {
      await api.haDrillStop();
      await reload();
    } catch (err) {
      setError(failText(err));
    } finally {
      setBusy(false);
    }
  }

  const result = drill?.result;
  return (
    <section className={styles.tool}>
      <h3 className={styles.toolTitle}>{t("ha.tool.drill.title")}</h3>
      <p className={styles.toolDesc}>{t("ha.tool.drill.desc")}</p>
      {status.peers.length === 0 ? (
        <p className={styles.muted}>{t("ha.tool.drill.needPeer")}</p>
      ) : drainedHere && drainedUntil != null ? (
        <div className={styles.drillLive} aria-live="polite">
          <p>{t("ha.tool.drill.drainedHere", { s: Math.max(0, Math.ceil((drainedUntil - now) / 1000)) })}</p>
          <button className={styles.secondary} type="button" onClick={stop} disabled={busy}>
            {t("ha.tool.drill.stop")}
          </button>
        </div>
      ) : active && drill ? (
        <div className={styles.drillLive} aria-live="polite">
          <p>
            {t("ha.tool.drill.running", {
              node: name(drill.nodeId),
              s: Math.max(0, Math.ceil((drill.untilMs - now) / 1000)),
            })}
          </p>
          <button className={styles.secondary} type="button" onClick={stop} disabled={busy}>
            {t("ha.tool.drill.stop")}
          </button>
        </div>
      ) : (
        <div className={styles.toolForm}>
          <label className={styles.field}>
            <span>{t("ha.tool.target")}</span>
            <select className={styles.select} value={node} onChange={(e) => setNode(e.target.value)}>
              {nodes.map((id) => (
                <option key={id} value={id}>
                  {name(id)}
                </option>
              ))}
            </select>
          </label>
          <label className={styles.field}>
            <span>{t("ha.tool.drill.duration")}</span>
            <select
              className={styles.select}
              value={seconds}
              onChange={(e) => setSeconds(Number(e.target.value))}
            >
              {DRILL_SECONDS.map((s) => (
                <option key={s} value={s}>
                  {t("ha.dx.dur.s", { n: s })}
                </option>
              ))}
            </select>
          </label>
          <button className={styles.secondary} type="button" onClick={() => setConfirm(true)} disabled={busy}>
            {t("ha.tool.drill.start")}
          </button>
        </div>
      )}
      {error && !confirm && <p className={styles.error}>{error}</p>}
      {drill && result && !active && (
        <div className={styles.result}>
          <p className={styles.resultHead} data-state={result.silent.length ? "warn" : "ok"}>
            {t("ha.tool.drill.resultHead", {
              node: name(drill.nodeId),
              time: new Date(drill.startedMs).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" }),
            })}
          </p>
          {result.before === 0 ? (
            <p className={styles.muted}>{t("ha.tool.drill.noDevices")}</p>
          ) : (
            <>
              <p>
                {t("ha.tool.drill.moved", { moved: nf.format(result.moved.length), before: nf.format(result.before) })}
              </p>
              {result.silent.length > 0 && (
                <>
                  <p className={styles.muted}>{t("ha.tool.drill.silentHead")}</p>
                  <ul className={styles.deviceList}>
                    {result.silent.slice(0, 20).map((d) => (
                      <li key={d.client}>
                        {d.name ?? ""} <span className={styles.mono}>{d.client}</span>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </>
          )}
          {!result.complete && <p className={styles.faint}>{t("ha.tool.drill.pending")}</p>}
        </div>
      )}
      {confirm && (
        <ConfirmDialog
          title={t("ha.tool.drill.confirmTitle", { node: name(node) })}
          body={t("ha.tool.drill.confirmBody", { s: seconds })}
          details={error ? <p className={styles.error}>{error}</p> : undefined}
          confirmLabel={t("ha.tool.drill.start")}
          cancelLabel={t("ha.cancel")}
          busy={busy}
          onConfirm={start}
          onCancel={() => {
            setConfirm(false);
            setError(null);
          }}
        />
      )}
    </section>
  );
}

function BundleTool() {
  const { t } = useI18n();
  return (
    <section className={styles.tool}>
      <h3 className={styles.toolTitle}>{t("ha.tool.bundle.title")}</h3>
      <p className={styles.toolDesc}>{t("ha.tool.bundle.desc")}</p>
      <a className={styles.secondary} href="/api/ha/diagnostics" download>
        {t("ha.tool.bundle.download")}
      </a>
    </section>
  );
}

function AlertsTool() {
  const { t } = useI18n();
  const [notifications, setNotifications] = useState<NotificationSettings | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    api
      .settings(controller.signal)
      .then((s) => setNotifications(s.notifications ?? null))
      .catch(() => undefined);
    return () => controller.abort();
  }, []);
  const on = !!notifications?.enabled && (notifications.onSyncOutage ?? true);
  return (
    <section className={styles.tool}>
      <h3 className={styles.toolTitle}>{t("ha.tool.alerts.title")}</h3>
      <p className={styles.toolDesc}>{t("ha.tool.alerts.desc")}</p>
      {notifications && (
        <p className={styles.toolState} data-state={on ? "ok" : "warn"}>
          {!notifications.enabled
            ? t("ha.tool.alerts.notifOff")
            : on
              ? t("ha.tool.alerts.on", { m: notifications.syncOutageMinutes ?? 15 })
              : t("ha.tool.alerts.off")}
        </p>
      )}
      <Link className={styles.secondary} to="/einstellungen#benachrichtigungen">
        {t("ha.tool.alerts.link")}
      </Link>
    </section>
  );
}

/** Reiter "Werkzeuge". */
export function ToolsTab({
  status,
  insights,
  clockOffset,
  reload,
}: {
  status: HaStatus;
  insights: HaInsights | null;
  clockOffset: number;
  reload: () => Promise<void>;
}) {
  return (
    <div className={styles.tools}>
      <TestTool status={status} />
      <DrillTool status={status} insights={insights} clockOffset={clockOffset} reload={reload} />
      <BundleTool />
      <AlertsTool />
    </div>
  );
}
