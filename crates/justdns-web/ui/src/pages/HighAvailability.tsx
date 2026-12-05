import { useCallback, useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import {
  DiagnoseTab,
  ToolsTab,
  formatDuration,
  nodeNamer,
  hostOf,
  useHaInsights,
} from "../components/HaInsights";
import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import {
  ApiError,
  api,
  type HaInsights,
  type HaPeer,
  type HaPeerLive,
  type HaStatus,
  type HaPrefer,
  type NodeConfig,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import {
  CLUSTER_NODE_PHASE_KEY,
  CLUSTER_PHASE_KEY,
  clusterNodeErrorText,
  clusterNodeWaitText,
  useClusterUpdate,
} from "../lib/useClusterUpdate";
import { ClusterUpdateFocus } from "../components/ClusterUpdateFocus";
import { UpdaterHint, containerHex, type UpdaterHintNode } from "../components/UpdaterHint";
import { RestoreDownload } from "../components/RestoreDownload";

/** Server text for a 404 from the other node. */
const PEER_NOT_FOUND = "the other node answered 404";
import styles from "./HighAvailability.module.css";

/** How often the status refreshes while the page is open, so a sync that runs on
 *  the background thread shows up here without a reload. */
const REFRESH_MS = 5_000;

const TABS = ["nodes", "diagnose", "tools", "update"] as const;
type Tab = (typeof TABS)[number];

/** The most nodes a cluster holds (one node plus up to three peers). */
const MAX_NODES = 4;

/** The health of one peer, derived from the last sync and any error. */
type Health = "ok" | "stale" | "error" | "pending";

function peerHealth(peer: HaPeer, intervalSecs: number): Health {
  if (peer.lastError) return "error";
  if (peer.lastSyncMs == null) return "pending";
  // A healthy peer syncs every interval; allow a few missed cycles before the dot
  // turns amber, so a single slow round does not look like a fault.
  const staleAfter = Math.max(intervalSecs * 3, 60) * 1_000;
  return Date.now() - peer.lastSyncMs < staleAfter ? "ok" : "stale";
}

/** Load the HA status and keep it fresh. What is on screen stays put across a
 *  refetch so the panel never flashes empty. */
function useHaStatus() {
  const { t } = useI18n();
  const { refresh: refreshAuth } = useAuth();
  const [status, setStatus] = useState<HaStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Every reload (poll and after each HA action) also re-reads the session's
  // primary flag, so canEdit follows role changes at once.
  const reload = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const next = await api.haStatus(signal);
        setStatus(next);
        setError(null);
      } catch (err) {
        if (signal?.aborted) return;
        setError(err instanceof Error ? err.message : t("ha.loadFailed"));
      }
      if (!signal?.aborted) await refreshAuth();
    },
    [t, refreshAuth],
  );

  useEffect(() => {
    const controller = new AbortController();
    reload(controller.signal);
    const timer = setInterval(() => reload(controller.signal), REFRESH_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [reload]);

  return { status, error, reload };
}

export function HighAvailability() {
  const { lang, t } = useI18n();
  const { status, error, reload } = useHaStatus();

  if (error && !status) {
    return (
      <div className={styles.page}>
        <Header nodeId={null} />
        <p className={styles.banner}>{error}</p>
      </div>
    );
  }
  if (!status) {
    return (
      <div className={styles.page}>
        <Header nodeId={null} />
      </div>
    );
  }

  return (
    <div className={styles.page}>
      <Header nodeId={status.nodeId} />
      {status.paired ? (
        <Cluster status={status} lang={lang} reload={reload} />
      ) : (
        <>
          <p className={styles.hint}>{t("ha.leadMore")}</p>
          <Wizard status={status} reload={reload} />
        </>
      )}
    </div>
  );
}

function Header({ nodeId }: { nodeId: string | null }) {
  const { t } = useI18n();
  return (
    <header className={styles.header}>
      <div>
        <h1 className={styles.title}>{t("ha.title")}</h1>
        <p className={styles.lead}>{t("ha.lead")}</p>
      </div>
      {nodeId && (
        <p className={styles.nodeId}>
          {t("ha.nodeId")}
          <code>{nodeId}</code>
        </p>
      )}
    </header>
  );
}

/** One step shell: a numbered marker that becomes a check when done, a title, and
 *  the step's body only while it is open. A done step's title reopens it, so a
 *  wrong value can be corrected without starting over. */
function Step({
  index,
  state,
  open,
  onToggle,
  title,
  children,
}: {
  index: number;
  state: "done" | "active" | "upcoming";
  open: boolean;
  onToggle?: () => void;
  title: string;
  children?: React.ReactNode;
}) {
  const { t } = useI18n();
  const canReopen = state === "done" && onToggle;
  return (
    <section className={styles.step} data-state={state} data-open={open || undefined}>
      <div className={styles.marker} aria-hidden="true">
        {state === "done" ? (
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
            <path d="M5 13l4 4L19 7" />
          </svg>
        ) : (
          index
        )}
      </div>
      <div className={styles.stepBody}>
        <h2 className={styles.stepTitle}>
          {canReopen ? (
            <button
              type="button"
              className={styles.stepToggle}
              aria-expanded={open}
              onClick={onToggle}
            >
              {title}
              <span className={styles.doneTag}>{t("ha.stepDone")}</span>
              <span className={styles.editTag}>{open ? t("ha.stepClose") : t("ha.stepEdit")}</span>
            </button>
          ) : (
            title
          )}
        </h2>
        {open && <div className={styles.stepForm}>{children}</div>}
      </div>
    </section>
  );
}

/** The guided set-up: enable → shared key → own address → join, each step
 *  unlocking the next. A done step can be reopened to correct it. A node sits at
 *  the join step until it is pointed at another node (or another node joins it),
 *  then the view switches to the cluster list. */
function Wizard({ status, reload }: { status: HaStatus; reload: () => Promise<void> }) {
  const { t } = useI18n();
  // The first unfinished step is the active one.
  const active = !status.enabled ? 1 : !status.keySet ? 2 : !status.selfUrl ? 3 : 4;
  // A reopened done step; null shows the active step.
  const [reopened, setReopened] = useState<number | null>(null);
  const shown = reopened !== null && reopened < active ? reopened : active;
  const stepState = (n: number): "done" | "active" | "upcoming" =>
    n < active ? "done" : n === active ? "active" : "upcoming";
  const toggle = (n: number) => () => setReopened((cur) => (cur === n ? null : n));
  const save = async () => {
    await reload();
    setReopened(null);
  };
  const props = (n: number) => ({
    index: n,
    state: stepState(n),
    open: n === shown,
    onToggle: toggle(n),
  });

  return (
    <div className={styles.steps}>
      <Step {...props(1)} title={t("ha.enable.title")}>
        <EnableStep status={status} reload={save} />
      </Step>
      <Step {...props(2)} title={t("ha.key.title")}>
        <KeyStep status={status} reload={save} />
      </Step>
      <Step {...props(3)} title={t("ha.address.title")}>
        <AddressStep status={status} reload={save} />
      </Step>
      <Step {...props(4)} title={t("ha.connect.title")}>
        <ConnectStep reload={reload} />
      </Step>
    </div>
  );
}

function EnableStep({ status, reload }: { status: HaStatus; reload: () => Promise<void> }) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function toggle(next: boolean) {
    setBusy(true);
    setError(null);
    try {
      await api.haEnable(next);
      await reload();
    } catch (err) {
      setError(err instanceof Error && err.message ? err.message : t("ha.actionFailed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <p className={styles.stepLead}>{t("ha.enable.body")}</p>
      <div className={styles.inlineRow}>
        <Toggle
          checked={status.enabled}
          onChange={toggle}
          disabled={busy}
          label={t("ha.enable.toggleAria")}
        />
        <span className={styles.stateLabel}>
          {status.enabled ? t("ha.enable.on") : t("ha.enable.off")}
        </span>
      </div>
      {error && <p className={styles.fieldError}>{error}</p>}
    </>
  );
}

function KeyStep({ status, reload }: { status: HaStatus; reload: () => Promise<void> }) {
  const { t } = useI18n();
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (status.keyFromEnv) {
    return <p className={styles.stepLead}>{t("ha.key.fromEnv")}</p>;
  }

  async function save(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.haSetKey(value);
      setValue("");
      setSaved(true);
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.loadFailed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className={styles.form} onSubmit={save}>
      <p className={styles.stepLead}>{t("ha.key.body")}</p>
      <label className={styles.label} htmlFor="ha-key">
        {t("ha.key.label")}
      </label>
      <input
        id="ha-key"
        className={styles.input}
        type="password"
        autoComplete="off"
        value={value}
        placeholder={t("ha.key.placeholder")}
        onChange={(event) => setValue(event.target.value)}
      />
      {error && <p className={styles.fieldError}>{error}</p>}
      {saved && !error && <p className={styles.fieldOk}>{t("ha.key.saved")}</p>}
      <button className={styles.buttonPrimary} type="submit" disabled={busy || value.trim().length === 0}>
        {t("ha.key.save")}
      </button>
    </form>
  );
}

/** The node's own address: how the rest of the cluster reaches back to it. It is
 *  advertised in the roster, so without it a node can pull but stays invisible to
 *  new joiners. Prefilled from the browser's origin; the admin can correct it. */
function AddressStep({ status, reload }: { status: HaStatus; reload: () => Promise<void> }) {
  const { t } = useI18n();
  const fallback = typeof window !== "undefined" ? window.location.origin : "";
  const [value, setValue] = useState(status.selfUrl ?? fallback);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.haSetAddress(value.trim());
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.loadFailed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className={styles.form} onSubmit={save}>
      <p className={styles.stepLead}>{t("ha.address.body")}</p>
      <label className={styles.label} htmlFor="ha-self-url">
        {t("ha.address.label")}
      </label>
      <input
        id="ha-self-url"
        className={styles.input}
        type="url"
        inputMode="url"
        value={value}
        placeholder={t("ha.address.placeholder")}
        onChange={(event) => setValue(event.target.value)}
      />
      <p className={styles.hint}>{t("ha.address.hint")}</p>
      {error && <p className={styles.fieldError}>{error}</p>}
      <button className={styles.buttonPrimary} type="submit" disabled={busy || value.trim().length === 0}>
        {t("ha.address.save")}
      </button>
    </form>
  );
}

/** Join the cluster by pointing at any one member (the seed). The rest of the mesh
 *  is discovered and connected automatically. */
function ConnectStep({ reload }: { reload: () => Promise<void> }) {
  const { t } = useI18n();
  const [url, setUrl] = useState("");
  const [prefer, setPrefer] = useState<HaPrefer>("peer");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function connect(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.haConnect(url.trim(), prefer);
      await reload();
    } catch (err) {
      const message = err instanceof Error ? err.message : "";
      setError(
        message.includes(PEER_NOT_FOUND)
          ? t("ha.connect.notFound")
          : t("ha.connect.failed", { error: message }),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className={styles.form} onSubmit={connect}>
      <p className={styles.stepLead}>{t("ha.connect.body")}</p>

      <label className={styles.label} htmlFor="ha-url">
        {t("ha.connect.url")}
      </label>
      <input
        id="ha-url"
        className={styles.input}
        type="url"
        inputMode="url"
        value={url}
        placeholder={t("ha.connect.urlPlaceholder")}
        onChange={(event) => setUrl(event.target.value)}
      />

      <span className={styles.label}>{t("ha.connect.prefer")}</span>
      <div className={styles.segmented} role="radiogroup" aria-label={t("ha.connect.prefer")}>
        <button
          type="button"
          role="radio"
          aria-checked={prefer === "peer"}
          data-active={prefer === "peer"}
          className={styles.segment}
          onClick={() => setPrefer("peer")}
        >
          {t("ha.connect.preferPeer")}
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={prefer === "local"}
          data-active={prefer === "local"}
          className={styles.segment}
          onClick={() => setPrefer("local")}
        >
          {t("ha.connect.preferLocal")}
        </button>
      </div>
      <p className={styles.hint}>{t("ha.connect.preferHint")}</p>
      <p className={styles.hint}>{t("ha.connect.primaryHint")}</p>

      {error && <p className={styles.fieldError}>{error}</p>}
      <button className={styles.buttonPrimary} type="submit" disabled={busy || url.trim().length === 0}>
        {t("ha.connect.action")}
      </button>
    </form>
  );
}

const HEALTH_KEY: Record<Health, "ha.health.ok" | "ha.health.stale" | "ha.health.error" | "ha.health.pending"> = {
  ok: "ha.health.ok",
  stale: "ha.health.stale",
  error: "ha.health.error",
  pending: "ha.health.pending",
};

/** The cluster view once meshed: this node plus every peer as a node list, a
 *  sync-now action, and a leave-cluster action. */
/** A small copy-to-clipboard button. Falls back silently when the clipboard is
 *  unavailable (e.g. an insecure context) — the value stays on screen to copy. */
function HaCopyButton({ value }: { value: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className={styles.copyButton}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(value);
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1500);
        } catch {
          // Clipboard blocked: the value is shown for manual copying.
        }
      }}
    >
      {copied ? t("ha.copied") : t("ha.copy")}
    </button>
  );
}

/** The guided "add another node" panel in the cluster view. Collapsed by default;
 *  when expanded it walks the admin through enabling HA on the new node, setting
 *  the same shared key (revealed and copyable here), and entering one seed address
 *  — the new node then meshes with the rest on its own. Hidden work, surfaced only
 *  when there is still room (up to four nodes). */
function AddNodeGuide({ status }: { status: HaStatus }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [revealBusy, setRevealBusy] = useState(false);
  const [revealError, setRevealError] = useState<string | null>(null);
  // Password prompt before the reveal; null = closed.
  const [revealPw, setRevealPw] = useState<string | null>(null);
  const [revealCode, setRevealCode] = useState("");
  const nodeCount = status.peers.length + 1;
  const full = nodeCount >= MAX_NODES;

  function closePrompt() {
    setRevealPw(null);
    setRevealCode("");
  }

  async function reveal(event: React.FormEvent) {
    event.preventDefault();
    if (!revealPw) return;
    setRevealBusy(true);
    setRevealError(null);
    try {
      const { key } = await api.haRevealKey(revealPw, revealCode.trim() || undefined);
      if (key) {
        setRevealed(key);
        closePrompt();
      } else {
        setRevealError(t("ha.addNode.keyError"));
      }
    } catch (err) {
      setRevealError(
        err instanceof ApiError && (err.status === 401 || err.status === 403)
          ? t("ha.addNode.revealWrong")
          : t("ha.addNode.keyError"),
      );
    } finally {
      setRevealBusy(false);
    }
  }

  return (
    <div className={styles.addNode}>
      <button
        type="button"
        className={styles.addNodeToggle}
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
      >
        <span>{t("ha.addNode.title")}</span>
        <span className={styles.addNodeCount}>
          {t("ha.addNode.count", { n: nodeCount, max: MAX_NODES })}
        </span>
      </button>

      {open && (
        <div className={styles.addNodePanel}>
          {full ? (
            <p className={styles.hint}>{t("ha.addNode.full")}</p>
          ) : (
            <ol className={styles.addNodeSteps}>
              <li>{t("ha.addNode.step1")}</li>
              <li>
                <div className={styles.addNodeStepText}>{t("ha.addNode.step2")}</div>
                <div className={styles.addNodeControl}>
                  {status.keyFromEnv ? (
                    <span className={styles.hint}>{t("ha.addNode.keyEnv")}</span>
                  ) : revealed ? (
                    <>
                      <code className={styles.addNodeValue}>{revealed}</code>
                      <HaCopyButton value={revealed} />
                      <button
                        type="button"
                        className={styles.linkButton}
                        onClick={() => setRevealed(null)}
                      >
                        {t("ha.addNode.hideKey")}
                      </button>
                    </>
                  ) : revealPw !== null ? (
                    <form className={styles.form} onSubmit={reveal}>
                      <label className={styles.nodeField}>
                        <span>{t("ha.addNode.revealPassword")}</span>
                        <input
                          className={styles.input}
                          type="password"
                          autoComplete="current-password"
                          autoFocus
                          value={revealPw}
                          onChange={(event) => setRevealPw(event.target.value)}
                        />
                      </label>
                      <label className={styles.nodeField}>
                        <span>{t("ha.addNode.revealCode")}</span>
                        <input
                          className={styles.input}
                          type="text"
                          inputMode="numeric"
                          autoComplete="one-time-code"
                          value={revealCode}
                          onChange={(event) => setRevealCode(event.target.value)}
                        />
                      </label>
                      <div className={styles.inlineRow}>
                        <button
                          type="submit"
                          className={styles.buttonSecondary}
                          disabled={revealBusy || revealPw === ""}
                        >
                          {t("ha.addNode.showKey")}
                        </button>
                        <button
                          type="button"
                          className={styles.linkButton}
                          onClick={closePrompt}
                          disabled={revealBusy}
                        >
                          {t("ha.cancel")}
                        </button>
                      </div>
                    </form>
                  ) : (
                    <button
                      type="button"
                      className={styles.buttonSecondary}
                      onClick={() => {
                        setRevealError(null);
                        setRevealPw("");
                      }}
                      disabled={!status.keySet}
                    >
                      {t("ha.addNode.showKey")}
                    </button>
                  )}
                  {revealError && <span className={styles.fieldError}>{revealError}</span>}
                </div>
              </li>
              <li>
                <div className={styles.addNodeStepText}>{t("ha.addNode.step3")}</div>
                <div className={styles.addNodeControl}>
                  {status.selfUrl ? (
                    <>
                      <code className={styles.addNodeValue}>{status.selfUrl}</code>
                      <HaCopyButton value={status.selfUrl} />
                    </>
                  ) : (
                    <span className={styles.hint}>{t("ha.addNode.seedUnset")}</span>
                  )}
                </div>
              </li>
            </ol>
          )}
        </div>
      )}
    </div>
  );
}

/** Updater-Zustand aller Nodes für den Hinweis auf der Hauptnode. */
function hintNodes(
  status: HaStatus,
  insights: HaInsights | null,
  t: ReturnType<typeof useI18n>["t"],
): UpdaterHintNode[] {
  if (!insights) return [];
  const own = insights.own.updater;
  const nodes: UpdaterHintNode[] = [
    {
      key: status.nodeId,
      label: status.selfUrl ? `${t("updaterHint.thisNode")} · ${hostOf(status.selfUrl)}` : t("updaterHint.thisNode"),
      present: own.present,
      selfUpdate: own.selfupdate,
      containerId: containerHex(own.container),
      unraid: own.unraid,
    },
  ];
  for (const peer of status.peers) {
    const peerLive = peer.peerNodeId ? insights.peers[peer.peerNodeId] : undefined;
    const live = peerLive?.updater;
    // Ohne aktuelle Meldung (oder Node gerade nicht erreichbar): kein Hinweis.
    if (!live || peerLive?.failingSinceMs !== undefined) continue;
    nodes.push({
      key: peer.peerNodeId ?? peer.url,
      label: hostOf(peer.url),
      present: live.present,
      selfUpdate: live.selfupdate,
      containerId: containerHex(live.container),
      unraid: live.unraid,
    });
  }
  return nodes;
}

/** Update the whole cluster in order from the primary: a background update check,
 *  a password-confirmed start (typed twice), then live per-node progress. Shown
 *  only on the primary, when there are peers. */
function ClusterUpdatePanel({ status, insights }: { status: HaStatus; insights: HaInsights | null }) {
  const { t } = useI18n();
  const cu = useClusterUpdate();
  const [dialogOpen, setDialogOpen] = useState(false);
  const [upToDate, setUpToDate] = useState(false);
  const [target, setTarget] = useState<string | null>(null);

  const { state } = cu;

  async function openDialog() {
    setUpToDate(false);
    cu.clearError();
    // Check for a release first, so the admin is not asked for a backup password
    // when there is nothing to update to. A failed check (null) does not block —
    // the dialog still opens so they can proceed.
    const info = await cu.check();
    if (info && !info.updateAvailable) {
      setUpToDate(true);
      return;
    }
    setTarget(info?.latestVersion ?? null);
    setDialogOpen(true);
  }

  function closeDialog() {
    setDialogOpen(false);
  }

  const hinted = !!state?.nodes.some((node) => node.hint);

  async function confirmStart() {
    if (await cu.start()) closeDialog();
  }

  return (
    <div className={styles.clusterUpdate}>
      <div className={styles.nodeManageRow}>
        <span className={styles.clusterUpdateLabel}>{t("ha.cluster.updateHeading")}</span>
        <button
          type="button"
          className={styles.linkButton}
          onClick={openDialog}
          disabled={cu.busy || cu.running || cu.checking}
        >
          {cu.checking ? t("update.checking") : t("ha.cluster.updateButton")}
        </button>
      </div>
      <p className={styles.summarySub}>{t("ha.cluster.updateHint")}</p>
      {!cu.running && <UpdaterHint nodes={hintNodes(status, insights, t)} />}

      {upToDate && <p className={styles.summarySub}>{t("update.upToDate")}</p>}
      {cu.error && <p className={styles.fieldError}>{cu.error}</p>}

      <ClusterUpdateFocus cluster={cu} />

      {state && state.phase !== "idle" && (
        <div className={styles.clusterUpdateState}>
          <p className={styles.clusterUpdateOverall} data-phase={state.phase}>
            {t(CLUSTER_PHASE_KEY[state.phase])}
            {state.target ? ` → ${state.target}` : ""}
          </p>
          {state.message && !hinted && <p className={styles.fieldError}>{state.message}</p>}
          <ul className={styles.clusterUpdateNodes}>
            {state.nodes.map((node) => (
              <li key={node.nodeId} className={styles.clusterUpdateNode}>
                <span className={styles.clusterNodeLabel}>
                  {node.label}
                  {node.isPrimary ? ` (${t("ha.cluster.primaryTag")})` : ""}
                </span>
                <span className={styles.clusterNodePhase} data-phase={node.phase}>
                  {t(CLUSTER_NODE_PHASE_KEY[node.phase])}
                  {clusterNodeWaitText(node, state.nowMs, t)}
                </span>
                {(node.hint || node.error) && (
                  <span className={styles.clusterNodeError}>{clusterNodeErrorText(node, t)}</span>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}

      {dialogOpen && (
        <ConfirmDialog
          title={t("ha.cluster.updateTitle")}
          body={
            target
              ? `${t("ha.cluster.updateBody")} → ${target}`
              : t("ha.cluster.updateBody")
          }
          details={
            <>
              <RestoreDownload />
              {cu.error && <p className={styles.fieldError}>{cu.error}</p>}
            </>
          }
          confirmLabel={t("ha.cluster.updateButton")}
          cancelLabel={t("ha.cancel")}
          busy={cu.busy}
          onConfirm={confirmStart}
          onCancel={closeDialog}
        />
      )}
    </div>
  );
}

function Cluster({
  status,
  lang,
  reload,
}: {
  status: HaStatus;
  lang: string;
  reload: () => Promise<void>;
}) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [pendingRemove, setPendingRemove] = useState<HaPeer | null>(null);
  const [synced, setSynced] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dialogError, setDialogError] = useState<string | null>(null);

  // Cluster-wide health is the worst of the peers, so one node in trouble is not
  // hidden behind the others.
  const order: Health[] = ["error", "stale", "pending", "ok"];
  const worst = status.peers
    .map((peer) => peerHealth(peer, status.intervalSecs))
    .sort((a, b) => order.indexOf(a) - order.indexOf(b))[0];
  const clusterHealth: Health = worst ?? "pending";
  const nodeCount = status.peers.length + 1;

  const [params, setParams] = useSearchParams();
  const tab = (TABS as readonly string[]).includes(params.get("tab") ?? "")
    ? (params.get("tab") as Tab)
    : "diagnose";
  const setTab = (next: Tab) =>
    setParams(
      (prev) => {
        const out = new URLSearchParams(prev);
        out.set("tab", next);
        return out;
      },
      { replace: true },
    );
  const { insights, coverage, failed, coverageFailed, clockOffset, reload: reloadInsights } =
    useHaInsights(true);
  const name = nodeNamer(status, t);
  const versions = new Map<string, string[]>();
  for (const [id, version] of [
    [status.nodeId, status.version] as const,
    ...status.peers.map((p) => [p.peerNodeId ?? p.url, p.peerVersion] as const),
  ]) {
    if (version) {
      const label = id.includes("://") ? hostOf(id) : name(id);
      versions.set(version, [...(versions.get(version) ?? []), label]);
    }
  }
  const drainingUntil = insights?.own.drainingUntilMs;

  const failText = (err: unknown) =>
    err instanceof Error && err.message ? err.message : t("ha.actionFailed");

  async function syncNow() {
    setBusy(true);
    setSynced(false);
    setActionError(null);
    try {
      await api.haSyncNow();
      setSynced(true);
      await Promise.all([reload(), reloadInsights()]);
    } catch (err) {
      setActionError(failText(err));
    } finally {
      setBusy(false);
    }
  }

  async function confirmRemove() {
    const nodeId = pendingRemove?.peerNodeId;
    if (!nodeId) return;
    setBusy(true);
    setDialogError(null);
    try {
      await api.haDisconnect(nodeId);
      setPendingRemove(null);
      await reload();
    } catch (err) {
      setDialogError(failText(err));
    } finally {
      setBusy(false);
    }
  }

  async function leave() {
    setBusy(true);
    setDialogError(null);
    try {
      await api.haDisconnect();
      setLeaving(false);
      await reload();
    } catch (err) {
      setDialogError(failText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={styles.summary}>
      <div className={styles.toolbar}>
        <div className={styles.summaryHead}>
          <span className={styles.dot} data-health={clusterHealth} aria-hidden="true" />
          <div>
            <p className={styles.summaryState}>{t(HEALTH_KEY[clusterHealth])}</p>
            <p className={styles.summarySub}>{t("ha.clusterSize", { n: nodeCount })}</p>
          </div>
        </div>
        <div className={styles.toolbarActions}>
          <button className={styles.buttonPrimary} type="button" onClick={syncNow} disabled={busy}>
            {t("ha.syncNow")}
          </button>
          <button className={styles.buttonDanger} type="button" onClick={() => setLeaving(true)} disabled={busy}>
            {t("ha.leave")}
          </button>
        </div>
      </div>

      {synced && <p className={styles.fieldOk}>{t("ha.synced")}</p>}
      {actionError && <p className={styles.fieldError}>{actionError}</p>}

      {drainingUntil && (
        <p className={styles.warnBanner} role="status">
          {t("ha.dx.draining", {
            time: new Date(drainingUntil).toLocaleTimeString(lang, {
              hour: "2-digit",
              minute: "2-digit",
              second: "2-digit",
            }),
          })}
        </p>
      )}
      {versions.size > 1 && (
        <p className={styles.warnBanner}>
          {t("ha.dx.versionMismatch", {
            list: [...versions].map(([v, nodes]) => `${nodes.join(", ")}: ${v}`).join("; "),
          })}
        </p>
      )}

      <Seg
        className={styles.tabs}
        options={TABS.map((value) => ({ value, label: t(`ha.tab.${value}`) }))}
        value={tab}
        onChange={setTab}
        ariaLabel={t("ha.tabsAria")}
        scroll
      />

      {tab === "nodes" && (
        <>
          <ul className={styles.nodeList}>
            <SelfNode status={status} reload={reload} insights={insights} />
            {status.peers.map((peer) => (
              <PeerNode
                key={peer.peerNodeId ?? peer.url}
                peer={peer}
                health={peerHealth(peer, status.intervalSecs)}
                lang={lang}
                busy={busy}
                onRemove={setPendingRemove}
                status={status}
                reload={reload}
                live={peer.peerNodeId ? insights?.peers[peer.peerNodeId] : undefined}
                nowMs={insights?.nowMs}
              />
            ))}
          </ul>
          <AddNodeGuide status={status} />
        </>
      )}

      {tab === "diagnose" && (
        <DiagnoseTab
          status={status}
          insights={insights}
          coverage={coverage}
          failed={failed}
          coverageFailed={coverageFailed}
        />
      )}

      {tab === "tools" && (
        <ToolsTab status={status} insights={insights} clockOffset={clockOffset} reload={reloadInsights} />
      )}

      {tab === "update" &&
        (status.peers.length === 0 ? (
          <p className={styles.hint}>{t("ha.tool.drill.needPeer")}</p>
        ) : status.isPrimary ? (
          <ClusterUpdatePanel status={status} insights={insights} />
        ) : (
          <p className={styles.hint}>{t("ha.dx.updateOnlyPrimary")}</p>
        ))}

      {leaving && (
        <ConfirmDialog
          title={t("ha.leave")}
          body={t("ha.leaveConfirm")}
          details={dialogError ? <p className={styles.fieldError}>{dialogError}</p> : undefined}
          confirmLabel={t("ha.leave")}
          cancelLabel={t("ha.cancel")}
          busy={busy}
          onConfirm={leave}
          onCancel={() => {
            setLeaving(false);
            setDialogError(null);
          }}
        />
      )}

      {pendingRemove && (
        <ConfirmDialog
          title={t("ha.removeNodeTitle")}
          body={t("ha.removeNodeConfirm")}
          details={
            <div className={styles.removeDetails}>
              <div className={styles.removeIdentity}>
                <span className={styles.removeAddress}>{pendingRemove.url}</span>
                {pendingRemove.peerNodeId && (
                  <code className={styles.nodeIdCode}>{pendingRemove.peerNodeId}</code>
                )}
              </div>
              <ul className={styles.removeConsequences}>
                <li>{t("ha.removeNodeConseqSync")}</li>
                <li>{t("ha.removeNodeConseqNotify")}</li>
                <li>{t("ha.removeNodeConseqGhost")}</li>
              </ul>
              {dialogError && <p className={styles.fieldError}>{dialogError}</p>}
            </div>
          }
          confirmLabel={t("ha.removeNodeAction")}
          cancelLabel={t("ha.cancel")}
          busy={busy}
          onConfirm={confirmRemove}
          onCancel={() => {
            setPendingRemove(null);
            setDialogError(null);
          }}
        />
      )}
    </div>
  );
}

/** Per-node management, shown on every node card (this node and each peer): the
 *  primary badge or a "make primary / take over" action, a node-settings editor
 *  for the fields that never sync (name, DoT/DoH hostname, certificate ids,
 *  block-page IPs), and a remote-update trigger. Editing and updating are only
 *  offered from the managing node; designating a primary is always offered so a
 *  surviving node can take over a dead one. */
function NodeManage({
  nodeId,
  status,
  reload,
}: {
  nodeId: string;
  status: HaStatus;
  reload: () => Promise<void>;
}) {
  const { t } = useI18n();
  const isPrimaryNode = status.primaryNodeId != null && status.primaryNodeId === nodeId;
  const hasPrimary = status.primaryNodeId != null && status.primaryNodeId !== "";
  // "Managing" = this (self) node may drive the others: it is the primary, or no
  // primary is designated yet.
  const managing = status.isPrimary;

  const [editing, setEditing] = useState(false);
  const [config, setConfig] = useState<NodeConfig | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [updateOpen, setUpdateOpen] = useState(false);

  async function openEditor() {
    setEditing(true);
    setError(null);
    setSaved(false);
    setConfig(null);
    try {
      setConfig(await api.haNodeConfig(nodeId));
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.node.loadFailed"));
    }
  }

  async function saveConfig(event: React.FormEvent) {
    event.preventDefault();
    if (!config) return;
    setBusy(true);
    setError(null);
    try {
      await api.haSetNodeConfig(nodeId, config);
      setSaved(true);
      setEditing(false);
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.node.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  async function makePrimary() {
    setBusy(true);
    setError(null);
    try {
      await api.haSetPrimary(nodeId);
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.node.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  async function runUpdate() {
    setBusy(true);
    setError(null);
    try {
      await api.haNodeUpdate(nodeId);
      setUpdateOpen(false);
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("ha.node.updateFailed"));
    } finally {
      setBusy(false);
    }
  }

  const field = (key: keyof NodeConfig, label: string, placeholder?: string) => (
    <label className={styles.nodeField}>
      <span>{label}</span>
      <input
        className={styles.input}
        type="text"
        value={config?.[key] ?? ""}
        placeholder={placeholder}
        onChange={(event) =>
          setConfig((prev) => (prev ? { ...prev, [key]: event.target.value } : prev))
        }
      />
    </label>
  );

  return (
    <div className={styles.nodeManage}>
      <div className={styles.nodeManageRow}>
        {isPrimaryNode ? (
          <span className={styles.primaryBadge}>{t("ha.primaryBadge")}</span>
        ) : (
          <button
            type="button"
            className={styles.linkButton}
            onClick={makePrimary}
            disabled={busy}
          >
            {hasPrimary ? t("ha.takeOver") : t("ha.makePrimary")}
          </button>
        )}
        {managing && (
          <button
            type="button"
            className={styles.linkButton}
            onClick={() => (editing ? setEditing(false) : openEditor())}
            disabled={busy}
          >
            {t("ha.node.edit")}
          </button>
        )}
        {managing && (
          <button
            type="button"
            className={styles.linkButton}
            onClick={() => {
              setUpdateOpen(true);
              setError(null);
            }}
            disabled={busy}
          >
            {t("ha.node.update")}
          </button>
        )}
      </div>

      {saved && <p className={styles.fieldOk}>{t("ha.node.saved")}</p>}
      {error && <p className={styles.fieldError}>{error}</p>}

      {editing && config && (
        <form className={styles.nodeForm} onSubmit={saveConfig}>
          {field("instanceName", t("ha.node.name"))}
          {field("hostname", t("ha.node.hostname"), "dns.example.org")}
          {field("blockPageIpv4", t("ha.node.blockIpv4"), "10.0.0.2")}
          {field("blockPageIpv6", t("ha.node.blockIpv6"))}
          {field("dotCertId", t("ha.node.dotCert"))}
          {field("dohCertId", t("ha.node.dohCert"))}
          <div className={styles.nodeFormActions}>
            <button className={styles.copyButton} type="submit" disabled={busy}>
              {t("ha.node.save")}
            </button>
          </div>
        </form>
      )}

      {updateOpen && (
        <ConfirmDialog
          title={t("ha.node.updateTitle")}
          body={t("ha.node.updateBody")}
          confirmLabel={t("ha.node.update")}
          cancelLabel={t("ha.cancel")}
          busy={busy}
          onConfirm={runUpdate}
          onCancel={() => setUpdateOpen(false)}
        />
      )}
    </div>
  );
}

/** This node's own card in the cluster list, with an editable advertised address. */
function SelfNode({
  status,
  reload,
  insights,
}: {
  status: HaStatus;
  reload: () => Promise<void>;
  insights: HaInsights | null;
}) {
  const { t } = useI18n();
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(status.selfUrl ?? "");
  const [busy, setBusy] = useState(false);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      await api.haSetAddress(value.trim());
      setEditing(false);
      await reload();
    } finally {
      setBusy(false);
    }
  }

  const isPrimaryNode =
    status.primaryNodeId != null && status.primaryNodeId === status.nodeId;
  return (
    <li
      className={`${styles.nodeCard} ${styles.nodeCardSelf}`}
      data-primary={isPrimaryNode || undefined}
    >
      <div className={styles.nodeHead}>
        <span className={styles.nodeBadge}>{t("ha.thisNode")}</span>
        <code className={styles.nodeIdCode}>{status.nodeId}</code>
      </div>
      {editing ? (
        <form className={styles.inlineEdit} onSubmit={save}>
          <input
            className={styles.input}
            type="url"
            inputMode="url"
            value={value}
            aria-label={t("ha.address.label")}
            placeholder={t("ha.address.placeholder")}
            onChange={(event) => setValue(event.target.value)}
          />
          <button className={styles.copyButton} type="submit" disabled={busy}>
            {t("ha.address.save")}
          </button>
        </form>
      ) : (
        <dl className={styles.nodeMeta}>
          <div>
            <dt>{t("ha.selfAddress")}</dt>
            <dd>
              {status.selfUrl ?? t("ha.selfAddressUnset")}{" "}
              <button type="button" className={styles.linkButton} onClick={() => setEditing(true)}>
                {t("ha.editAddress")}
              </button>
            </dd>
          </div>
          <div>
            <dt>{t("ha.peerVersion")}</dt>
            <dd>{status.version}</dd>
          </div>
          <div>
            <dt>{t("ha.tracked", { n: status.tracked })}</dt>
            <dd>{status.tracked}</dd>
          </div>
          {insights && (
            <>
              <div>
                <dt>{t("ha.dx.links.uptime")}</dt>
                <dd>{formatDuration(insights.nowMs - insights.own.startedMs, t)}</dd>
              </div>
              <div>
                <dt>{t("ha.dx.links.updater")}</dt>
                <dd>{updaterLabel(insights.own.updater, t)}</dd>
              </div>
            </>
          )}
        </dl>
      )}
      <NodeManage nodeId={status.nodeId} status={status} reload={reload} />
    </li>
  );
}

/** One peer's card: a health dot, its identity and address, last sync, any error,
 *  and a remove action. */
function PeerNode({
  peer,
  health,
  lang,
  busy,
  onRemove,
  status,
  reload,
  live,
  nowMs,
}: {
  peer: HaPeer;
  health: Health;
  lang: string;
  busy: boolean;
  onRemove: (peer: HaPeer) => void;
  status: HaStatus;
  reload: () => Promise<void>;
  live?: HaPeerLive;
  nowMs?: number;
}) {
  const { t } = useI18n();
  const formatTime = (ms?: number) =>
    ms == null ? t("ha.lastSyncNever") : new Date(ms).toLocaleString(lang);

  const isPrimaryNode =
    status.primaryNodeId != null && status.primaryNodeId === peer.peerNodeId;
  return (
    <li className={styles.nodeCard} data-primary={isPrimaryNode || undefined}>
      <div className={styles.nodeHead}>
        <span className={styles.dot} data-health={health} aria-hidden="true" />
        <span className={styles.nodeState}>{t(HEALTH_KEY[health])}</span>
        {peer.peerNodeId && <code className={styles.nodeIdCode}>{peer.peerNodeId}</code>}
        {peer.peerNodeId && (
          <button
            type="button"
            className={styles.removeButton}
            onClick={() => onRemove(peer)}
            disabled={busy}
            aria-label={t("ha.removeNode")}
            title={t("ha.removeNode")}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M18 6 6 18M6 6l12 12" />
            </svg>
          </button>
        )}
      </div>
      <dl className={styles.nodeMeta}>
        <div>
          <dt>{t("ha.peerUrl")}</dt>
          <dd>{peer.url}</dd>
        </div>
        {peer.peerVersion && (
          <div>
            <dt>{t("ha.peerVersion")}</dt>
            <dd>{peer.peerVersion}</dd>
          </div>
        )}
        <div>
          <dt>{t("ha.lastSync")}</dt>
          <dd>{formatTime(peer.lastSyncMs)}</dd>
        </div>
        {live?.startedMs != null && nowMs != null && (
          <div>
            <dt>{t("ha.dx.links.uptime")}</dt>
            <dd>{formatDuration(nowMs - live.startedMs, t)}</dd>
          </div>
        )}
        <div>
          <dt>{t("ha.dx.links.updater")}</dt>
          <dd>{updaterLabel(live?.updater, t)}</dd>
        </div>
      </dl>
      {peer.lastError && <p className={styles.fieldError}>{t("ha.lastError")}: {peer.lastError}</p>}
      {peer.peerNodeId && <NodeManage nodeId={peer.peerNodeId} status={status} reload={reload} />}
    </li>
  );
}

function updaterLabel(
  updater: HaPeerLive["updater"],
  t: ReturnType<typeof useI18n>["t"],
): string {
  if (!updater) return t("ha.dx.unknown");
  if (!updater.present) return t("ha.dx.updater.missing");
  return updater.rc ? t("ha.dx.updater.ready") : t("ha.dx.updater.noRc");
}
