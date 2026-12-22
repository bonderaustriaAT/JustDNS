import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatDuration } from "../components/HaInsights";
import { CopyLine, UpdaterHint, containerHex, updaterNeed, type UpdaterHintNode } from "../components/UpdaterHint";
import { api, type ClusterHealth, type HealthNode, type NodeHealth } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import styles from "./Health.module.css";

/** Abfrage alle 10 s. */
const REFRESH_MS = 10_000;
const RAM_WARN = 0.85;
const DISK_WARN = 0.85;
const DISK_BAD = 0.95;
const DOC_BASE = "https://github.com/bonderaustriaAT/JustDNS/blob/main/docs/guides/";

type Tone = "ok" | "warn" | "bad" | "off";
type T = ReturnType<typeof useI18n>["t"];

const TONE_KEY: Record<Tone, MessageKey> = {
  ok: "health.tone.ok",
  warn: "health.tone.warn",
  bad: "health.tone.bad",
  off: "health.tone.off",
};

function worst(tones: Tone[]): Tone {
  if (tones.includes("bad")) return "bad";
  if (tones.includes("warn") || tones.includes("off")) return "warn";
  return "ok";
}

type UpdaterState = "ok" | "old" | "silent" | "missing" | "unknown" | "none";

/** Zustand des Updaters. `none` = keiner vorgesehen: Unraid, oder eine native
 * Installation, die ohne den Updater-Dienst eingerichtet wurde. */
function updaterState(node: HealthNode): UpdaterState {
  const u = node.updater;
  if (!u) return "unknown";
  if (u.unraid) return "none";
  if (u.present) return u.selfupdate === false ? "old" : "ok";
  if (u.beatMs != null) return "silent";
  // Ohne Bericht keine Laufzeit bekannt: kein Docker-Befehl raten. Nativ meldet
  // sich der Updater ueber denselben Herzschlag, fehlt er, hat der Betreiber ihn
  // bei der Installation abgewaehlt, und ein Docker-Befehl waere dort falsch.
  const runtime = node.health?.runtime;
  if (!runtime) return "unknown";
  if (runtime !== "docker" && runtime !== "podman") return "none";
  return "missing";
}

const UPDATER_TONE: Record<UpdaterState, Tone> = {
  ok: "ok",
  old: "warn",
  silent: "warn",
  missing: "off",
  unknown: "off",
  none: "off",
};

function ramTone(h?: NodeHealth): Tone {
  const ram = h?.ram;
  if (!ram) return "ok";
  if (ram.oomKills > 0) return "bad";
  const ceiling = ram.limit || ram.visible;
  if (ceiling && ram.used / ceiling > RAM_WARN) return "warn";
  return "ok";
}

function diskTone(h?: NodeHealth): Tone {
  const disk = h?.disk;
  if (!disk || !disk.total) return "ok";
  if (disk.kind === "layer") return "bad";
  const used = (disk.total - disk.free) / disk.total;
  if (used > DISK_BAD) return "bad";
  if (used > DISK_WARN) return "warn";
  return "ok";
}

function upstreamTone(h?: NodeHealth): Tone {
  if (h?.upstream === false) return "bad";
  return "ok";
}

function nodeTone(node: HealthNode): Tone {
  if (node.failingSinceMs != null) return "bad";
  const h = node.health;
  if (!h) return "off";
  return worst([
    ramTone(h),
    diskTone(h),
    upstreamTone(h),
    h.failing?.length ? "bad" : "ok",
    UPDATER_TONE[updaterState(node)] === "warn" ? "warn" : "ok",
  ]);
}

function nodeName(node: HealthNode, t: T): string {
  const name = node.health?.name?.trim();
  if (name) return name;
  if (node.url) return node.url.replace(/^[a-z]+:\/\//, "").replace(/\/$/, "");
  return node.isSelf ? t("health.thisNode") : node.nodeId;
}

function useBytes() {
  const { locale } = useI18n();
  return useMemo(() => {
    const fmt = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
    return (bytes: number): string => {
      const mb = bytes / 1024 / 1024;
      if (mb < 1024) return `${fmt.format(Math.round(mb))} MB`;
      return `${fmt.format(mb / 1024)} GB`;
    };
  }, [locale]);
}

function docUrl(lang: string, slug: string, anchor: string): string {
  return `${DOC_BASE}${slug}.${lang === "de" ? "de.md" : "md"}#${anchor}`;
}

function Dot({ tone }: { tone: Tone }) {
  return <span className={styles.dot} data-tone={tone} aria-hidden="true" />;
}

function Pill({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span className={styles.pill} data-tone={tone}>
      {children}
    </span>
  );
}

function Bar({ pct, tone, peak }: { pct: number; tone: Tone; peak?: number }) {
  return (
    <div className={styles.track} aria-hidden="true">
      <div className={styles.fill} data-tone={tone} style={{ inlineSize: `${Math.min(100, Math.max(0, pct))}%` }} />
      {peak != null && <div className={styles.peak} style={{ insetInlineStart: `${Math.min(100, peak)}%` }} />}
    </div>
  );
}

function RamBlock({ h }: { h: NodeHealth }) {
  const { t, lang } = useI18n();
  const bytes = useBytes();
  const ram = h.ram;
  const label = h.runtime === "host" ? t("health.ram.host") : t("health.ram.container");
  if (!ram) {
    return (
      <div className={styles.block}>
        <span className={styles.label}>{label}</span>
        <span className={styles.faint}>{t("health.notMeasurable")}</span>
      </div>
    );
  }
  // Grenze: Limit oder sichtbarer RAM; sonst Balken bis zur Spitze (Spitze bei 80 %)
  const ceiling = ram.limit || ram.visible;
  const base = ceiling || Math.max(ram.peak ?? 0, ram.used, 1) / 0.8;
  return (
    <div className={styles.block}>
      <div className={styles.rowBetween}>
        <span className={styles.label}>{label}</span>
        {ram.oomKills > 0 && <Pill tone="bad">{t("health.ram.oom", { n: ram.oomKills })}</Pill>}
      </div>
      <Bar pct={(ram.used / base) * 100} tone={ramTone(h)} peak={ram.peak != null ? (ram.peak / base) * 100 : undefined} />
      <div className={styles.barText}>
        <span>
          <b>{bytes(ram.used)}</b>{" "}
          {ram.limit
            ? t("health.ofLimit", { v: bytes(ram.limit) })
            : ram.visible
              ? t(h.runtime === "host" ? "health.ofVisibleHost" : "health.ofVisible", { v: bytes(ram.visible) })
              : t("health.ram.inUse")}
        </span>
        {ram.peak != null && <span className={styles.faint}>{t("health.ram.peak", { v: bytes(ram.peak) })}</span>}
      </div>
      {!ceiling && (
        <span className={styles.faint}>
          {t("health.noLimit")}{" "}
          <a className={styles.link} href={docUrl(lang, "health", t("health.anchor.ramLimit"))} target="_blank" rel="noreferrer">
            {t("health.ram.howVisible")}
            <span className={styles.srOnly}> {t("port.newTab")}</span>
          </a>
        </span>
      )}
    </div>
  );
}

function DiskBlock({ h }: { h: NodeHealth }) {
  const { t } = useI18n();
  const bytes = useBytes();
  const disk = h.disk;
  const label = h.runtime === "host" ? t("health.disk.host") : t("health.disk.container");
  if (!disk || !disk.total) {
    return (
      <div className={styles.block}>
        <span className={styles.label}>{label}</span>
        <span className={styles.faint}>{t("health.notMeasurable")}</span>
      </div>
    );
  }
  const where =
    disk.kind === "volume"
      ? t("health.disk.volume", { name: disk.source ?? "" })
      : disk.kind === "bind"
        ? t("health.disk.bind", { path: disk.source ?? "" })
        : disk.kind === "layer"
          ? t("health.disk.layer")
          : h.runtime === "lxc"
            ? t("health.disk.lxc")
            : t("health.disk.root");
  return (
    <div className={styles.block}>
      <span className={styles.label}>{label}</span>
      <Bar pct={((disk.total - disk.free) / disk.total) * 100} tone={diskTone(h)} />
      <div className={styles.barText}>
        <span>
          <b>{t("health.disk.free", { v: bytes(disk.free) })}</b> {t("health.ofLimit", { v: bytes(disk.total) })}
        </span>
        {disk.data != null && <span className={styles.faint}>{t("health.disk.data", { v: bytes(disk.data) })}</span>}
      </div>
      <span className={styles.faint} data-tone={disk.kind === "layer" ? "bad" : undefined}>
        {t("health.disk.where", { path: disk.path, where })}
      </span>
    </div>
  );
}

function UpdaterBlock({ node }: { node: HealthNode }) {
  const { t, locale } = useI18n();
  const state = updaterState(node);
  if (state === "none" || state === "unknown") return null;
  const tone = UPDATER_TONE[state];
  const beat = node.updater?.beatMs;
  const ago = (ms: number) => new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "short" }).format(ms);
  const sub =
    state === "ok"
      ? t(node.updater?.rc ? "health.updater.okBeta" : "health.updater.okStable")
      : state === "old"
        ? t("health.updater.oldSub")
        : state === "silent" && beat != null
          ? t("health.updater.silentSub", { at: ago(beat) })
          : t("health.updater.missingSub");
  return (
    <div className={styles.updater} data-tone={tone}>
      <div className={styles.rowBetween}>
        <span className={styles.label}>{t("health.updater.title")}</span>
        <span className={styles.updState}>
          <Dot tone={tone} />
          {t(`health.updater.${state}` as MessageKey)}
        </span>
      </div>
      <span className={styles.updSub}>{sub}</span>
      {state !== "ok" && (
        <a className={styles.link} href="#health-hints">
          {t("health.updater.fix")}
        </a>
      )}
    </div>
  );
}

function NodeCard({ node, nowMs, canRestart }: { node: HealthNode; nowMs: number; canRestart: boolean }) {
  const { t, locale } = useI18n();
  const tone = nodeTone(node);
  const h = node.health;
  const nf = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  const roleText = node.role === "primary" ? t("health.role.primary") : node.role === "follower" ? t("health.role.follower") : null;
  const short = (v?: string) => (v ? v.replace(/^v\d+\.\d+\.\d+-?/, "") || v : "");
  const [confirmRestart, setConfirmRestart] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const name = nodeName(node, t);
  // Warnen, wenn den Prozess niemand wieder startet. Aeltere Nodes melden noch
  // kein Feld; dort gilt die alte Annahme, dass nur ein Container beobachtet wird.
  const noSupervisor = h ? (h.supervisor ? h.supervisor === "none" : h.runtime === "host") : false;
  return (
    <article className={styles.card} data-tone={tone} aria-labelledby={`node-${node.nodeId}`}>
      <header className={styles.cardHead}>
        <div className={styles.cardId}>
          <h2 className={styles.cardName} id={`node-${node.nodeId}`}>
            <Dot tone={tone} />
            {nodeName(node, t)}
            {node.isSelf && <span className={styles.selfTag}>{t("health.self")}</span>}
          </h2>
          <p className={styles.faint}>
            {[node.url?.replace(/^[a-z]+:\/\//, "").replace(/\/$/, ""), roleText].filter(Boolean).join(" · ")}
          </p>
        </div>
        <Pill tone={tone}>{t(TONE_KEY[tone])}</Pill>
      </header>

      {node.failingSinceMs != null && (
        <p className={styles.alert}>{t("health.unreachable", { since: formatDuration(nowMs - node.failingSinceMs, t) })}</p>
      )}

      {!h ? (
        <p className={styles.faint}>{t("health.noReport")}</p>
      ) : (
        <>
          <RamBlock h={h} />
          <DiskBlock h={h} />
          <dl className={styles.kv}>
            <dt>{t("health.version")}</dt>
            <dd>
              {node.version ?? "?"}
              {h.updateAvailable && h.latest && (
                <span className={styles.newTag}>{t("health.newVersion", { v: short(h.latest) })}</span>
              )}
            </dd>
            <dt>{t("health.uptime")}</dt>
            <dd>{node.startedMs != null ? formatDuration(nowMs - node.startedMs, t) : "?"}</dd>
            <dt>{t("health.upstream")}</dt>
            <dd className={styles.withDot}>
              <Dot tone={h.upstream == null ? "off" : upstreamTone(h)} />
              {h.upstream == null ? t("health.unknown") : h.upstream ? t("health.upstream.ok") : t("health.upstream.fail")}
            </dd>
            <dt>{t("health.cpu")}</dt>
            <dd>{h.cpuPct != null ? `${nf.format(h.cpuPct)} %` : t("health.measuring")}</dd>
            <dt>{t("health.lists")}</dt>
            <dd className={styles.withDot}>
              {h.feedsError && <Dot tone="warn" />}
              {nf.format(h.listEntries)}
              {h.feedsError && <span className={styles.warnText}>{t("health.feedsFailed")}</span>}
            </dd>
            <dt>{t("health.runtime")}</dt>
            <dd>{[t(`health.rt.${h.runtime}` as MessageKey), h.net ? t(`health.net.${h.net}` as MessageKey) : null].filter(Boolean).join(", ")}</dd>
          </dl>
          <UpdaterBlock node={node} />
          <footer className={styles.listenerRow}>
            {(["udp", "tcp", "dot", "doh"] as const).map((key) => (
              <span key={key} className={styles.listener} data-up={h.listeners[key] || undefined}>
                {key === "udp" ? "UDP" : key === "tcp" ? "TCP" : key === "dot" ? "DoT" : "DoH"}
                <span className={styles.srOnly}>
                  {": "}
                  {h.listeners[key] ? t("health.listener.up") : t("health.listener.down")}
                </span>
              </span>
            ))}
            {h.listeners.ipv6 && (
              <span className={styles.listener} data-up>
                IPv6
                <span className={styles.srOnly}>{": "}{t("health.listener.up")}</span>
              </span>
            )}
            <span className={styles.flex} />
            <span className={styles.faint}>
              {h.qps != null ? `${nf.format(h.qps)} /s · ` : ""}
              {t("health.clients", { n: h.activeClients })}
            </span>
          </footer>
        </>
      )}

      {canRestart && (
        <div className={styles.restartRow}>
          <button
            type="button"
            className={styles.restartBtn}
            disabled={restarting}
            onClick={() => setConfirmRestart(true)}
          >
            {node.isSelf ? t("health.restart") : t("health.restartOther", { name })}
          </button>
        </div>
      )}

      {confirmRestart && (
        <ConfirmDialog
          title={node.isSelf ? t("health.restart") : t("health.restartOther", { name })}
          body={t("health.restartConfirm", { name })}
          details={noSupervisor ? <p className={styles.hostWarn}>{t("health.restartHostWarn")}</p> : undefined}
          confirmLabel={t("restart.now")}
          cancelLabel={t("restart.cancel")}
          busy={restarting}
          onCancel={() => setConfirmRestart(false)}
          onConfirm={() => {
            setRestarting(true);
            void api
              .restart(node.isSelf ? [] : [node.nodeId])
              .then(() => {
                setConfirmRestart(false);
                if (node.isSelf) window.location.reload();
              })
              .catch(() => setRestarting(false));
          }}
        />
      )}
    </article>
  );
}

interface Hint {
  key: string;
  tone: Tone;
  title: string;
  text?: string;
  command?: string;
  action?: { label: string; to?: string; href?: string };
}

function buildHints(data: ClusterHealth, t: T, lang: string): Hint[] {
  const hints: Hint[] = [];
  const bytes = (b: number) => `${Math.round(b / 1024 / 1024)} MB`;
  for (const node of data.nodes) {
    const name = nodeName(node, t);
    const h = node.health;
    if (node.failingSinceMs != null) {
      hints.push({
        key: `${node.nodeId}-down`,
        tone: "bad",
        title: t("health.hint.down", { name }),
        text: t("health.hint.downText"),
        action: { label: t("nav.ha"), to: "/ha" },
      });
      continue;
    }
    if (!h) {
      hints.push({ key: `${node.nodeId}-old`, tone: "off", title: t("health.hint.noReport", { name }), text: t("health.hint.noReportText") });
      continue;
    }
    if (h.failing?.length) {
      hints.push({
        key: `${node.nodeId}-failing`,
        tone: "bad",
        title: t("health.hint.failing", { name, list: h.failing.join(", ") }),
        action: { label: t("nav.systemLogs"), to: "/system" },
      });
    }
    if (h.upstream === false) {
      hints.push({
        key: `${node.nodeId}-up`,
        tone: "bad",
        title: t("health.hint.upstream", { name }),
        text: t("health.hint.upstreamText"),
        action: { label: t("nav.settings"), to: "/einstellungen" },
      });
    }
    if (h.ram && h.ram.oomKills > 0) {
      hints.push({
        key: `${node.nodeId}-oom`,
        tone: "bad",
        title: t("health.hint.oom", { name, n: h.ram.oomKills }),
        text: h.ram.limit ? t("health.hint.oomText", { limit: bytes(h.ram.limit) }) : undefined,
        action: { label: t("nav.systemLogs"), to: "/system" },
      });
    } else if (ramTone(h) === "warn") {
      hints.push({ key: `${node.nodeId}-ram`, tone: "warn", title: t("health.hint.ram", { name }), text: t("health.hint.ramText") });
    }
    if (h.disk?.kind === "layer") {
      hints.push({
        key: `${node.nodeId}-layer`,
        tone: "bad",
        title: t("health.hint.layer", { name }),
        text: t("health.hint.layerText", { path: h.disk.path }),
        action: { label: t("health.docs"), href: docUrl(lang, "health", t("health.anchor.layer")) },
      });
    } else if (diskTone(h) !== "ok" && h.disk) {
      hints.push({
        key: `${node.nodeId}-disk`,
        tone: diskTone(h),
        title: t("health.hint.disk", { name }),
        text: t("health.hint.diskText", { path: h.disk.path }),
        action: { label: t("nav.settings"), to: "/einstellungen" },
      });
    }
    if (h.listeners.ipv6 && h.net && h.net !== "host") {
      hints.push({
        key: `${node.nodeId}-ipv6net`,
        tone: "warn",
        title: t("health.hint.ipv6net", { name }),
        text: t("health.hint.ipv6netText"),
        action: { label: t("nav.settings"), to: "/einstellungen" },
      });
    }
    if (h.dhcpBlocked) {
      hints.push({
        key: `${node.nodeId}-dhcpnet`,
        tone: "bad",
        title: t("health.hint.dhcpnet", { name }),
        text: t("health.hint.dhcpnetText"),
        action: { label: t("health.docs"), href: docUrl(lang, "dhcp", t("health.anchor.dhcpnet")) },
      });
    }
    if (h.feedsError) {
      hints.push({ key: `${node.nodeId}-feeds`, tone: "warn", title: t("health.hint.feeds", { name }), action: { label: t("nav.lists"), to: "/listen/url" } });
    }
    if (updaterState(node) === "silent") {
      hints.push({
        key: `${node.nodeId}-silent`,
        tone: "warn",
        title: t("health.hint.silent", { name }),
        text: t("health.hint.silentText"),
        command: "docker ps -a --filter name=updater",
        action: { label: t("health.docs"), href: docUrl(lang, "updates", t("health.anchor.silent")) },
      });
    }
  }
  return hints;
}

export function Health() {
  const { t, lang } = useI18n();
  const { isAdmin } = useAuth();
  const [data, setData] = useState<ClusterHealth | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    let timer: number | undefined;
    // Nächster Abruf erst nach Antwort, keine Überholer.
    const load = () =>
      api
        .clusterHealth(controller.signal)
        .then((next) => {
          setData(next);
          setError(null);
        })
        .catch((err) => {
          if (!controller.signal.aborted) setError(err instanceof Error ? err.message : t("common.unknownError"));
        })
        .finally(() => {
          if (!controller.signal.aborted) timer = window.setTimeout(load, REFRESH_MS);
        });
    load();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [t]);

  const hints = useMemo(() => (data ? buildHints(data, t, lang) : []), [data, t, lang]);

  const updaterNodes: UpdaterHintNode[] = useMemo(() => {
    if (!data) return [];
    const cluster = data.nodes.length > 1;
    return data.nodes
      .filter((node) => {
        const state = updaterState(node);
        return state === "old" || state === "missing";
      })
      .map((node) => ({
        key: node.nodeId,
        label: cluster ? nodeName(node, t) : undefined,
        present: node.updater?.present ?? false,
        selfUpdate: node.updater?.selfupdate,
        containerId: containerHex(node.updater?.container),
        unraid: node.updater?.unraid,
      }))
      .filter((node) => updaterNeed(node) !== null);
  }, [data, t]);

  if (!data) {
    return (
      <div className={styles.page}>
        <header className={styles.head}>
          <h1 className={styles.title}>{t("health.title")}</h1>
          <p className={styles.intro}>{t("health.intro")}</p>
        </header>
        <p className={styles.note}>{error ? t("health.loadFailed", { error }) : t("health.loading")}</p>
      </div>
    );
  }

  const tones = data.nodes.map(nodeTone);
  const attention = tones.filter((tone) => tone !== "ok").length;
  const verdict: Tone = worst(tones);
  const newest = data.nodes.find((n) => n.health?.updateAvailable && n.health.latest)?.health?.latest;
  const single = data.nodes.length === 1;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <h1 className={styles.title}>{t("health.title")}</h1>
        <p className={styles.intro}>{t("health.intro")}</p>
      </header>

      <section className={styles.verdict} data-tone={verdict}>
        <div className={styles.verdictMain}>
          <span className={styles.ring} data-tone={verdict} aria-hidden="true">
            {data.nodes.length - attention}/{data.nodes.length}
          </span>
          <div>
            <p className={styles.verdictTitle}>
              {attention === 0
                ? single
                  ? t("health.verdict.okSingle")
                  : t("health.verdict.ok")
                : t("health.verdict.attention", { n: attention })}
            </p>
            <p className={styles.verdictSub}>
              {attention === 0 ? t("health.verdict.okSub") : t("health.verdict.attentionSub")}
            </p>
          </div>
        </div>
        <div className={styles.facts}>
          {newest && (
            <div>
              <span className={styles.label}>{t("health.fact.newVersion")}</span>
              <span className={styles.value}>{newest}</span>
              <Link className={styles.link} to="/system">
                {t("health.fact.updateWhere")}
              </Link>
            </div>
          )}
          {data.haEnabled && (
            <div>
              <span className={styles.label}>{t("health.fact.cluster")}</span>
              <span className={styles.value}>{t("health.fact.nodes", { n: data.nodes.length })}</span>
              <Link className={styles.link} to="/ha">
                {t("health.fact.syncWhere")}
              </Link>
            </div>
          )}
        </div>
      </section>

      {error && (
        <p className={styles.note} role="status">
          {t("health.staleError", { error })}
        </p>
      )}

      <div className={styles.cards} data-count={Math.min(data.nodes.length, 3)}>
        {data.nodes.map((node) => {
          const selfIsPrimary = data.nodes.find((n) => n.isSelf)?.role === "primary";
          const canRestart = isAdmin && (node.isSelf || (selfIsPrimary && node.failingSinceMs == null));
          return <NodeCard key={node.nodeId} node={node} nowMs={data.nowMs} canRestart={canRestart} />;
        })}
      </div>

      {(hints.length > 0 || updaterNodes.length > 0) && (
        <section className={styles.panel} aria-labelledby="health-hints">
          <h2 id="health-hints" className={styles.sectionTitle}>
            {t("health.hints")}
          </h2>
          {hints.length > 0 && (
            <ul className={styles.hints}>
              {hints.map((hint) => (
                <li key={hint.key}>
                  <Dot tone={hint.tone} />
                  <div className={styles.hintBody}>
                    <b>{hint.title}</b>
                    {hint.text && <p className={styles.faint}>{hint.text}</p>}
                    {hint.command && <CopyLine text={hint.command} label={hint.title} />}
                  </div>
                  {hint.action &&
                    (hint.action.to ? (
                      <Link className={styles.ghost} to={hint.action.to}>
                        {hint.action.label}
                      </Link>
                    ) : (
                      <a className={styles.ghost} href={hint.action.href} target="_blank" rel="noreferrer">
                        {hint.action.label}
                        <span className={styles.srOnly}> {t("port.newTab")}</span>
                      </a>
                    ))}
                </li>
              ))}
            </ul>
          )}
          {updaterNodes.length > 0 && (
            <div className={styles.updaterFix}>
              <UpdaterHint nodes={updaterNodes} />
              <a
                className={styles.link}
                href={docUrl(lang, "updates", t("health.anchor.refresh"))}
                target="_blank"
                rel="noreferrer"
              >
                {t("health.updater.docs")}
                <span className={styles.srOnly}> {t("port.newTab")}</span>
              </a>
            </div>
          )}
        </section>
      )}

      <p className={styles.foot}>{t("health.foot")}</p>
    </div>
  );
}
