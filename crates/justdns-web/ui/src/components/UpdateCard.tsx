import { useCallback, useEffect, useRef, useState } from "react";

import {
  ApiError,
  api,
  type HaStatus,
  type UpdateChannel,
  type UpdateInfo,
  type UpdateProgress,
  type UpdateStatus,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useClusterUpdate } from "../lib/useClusterUpdate";
import { focusFirst, trapTab } from "../lib/focus";
import { reloadToNewVersion } from "../lib/swUpdate";
import { ClusterUpdateProgress } from "./ClusterUpdateProgress";
import { ClusterUpdateFocus } from "./ClusterUpdateFocus";
import { UpdaterHint, updaterNeed } from "./UpdaterHint";
import {
  FocusBox,
  FocusSteps,
  UpdateFocus,
  shortDuration,
  useStepTimes,
  type FocusSegment,
} from "./UpdateFocus";
import { ConfirmDialog } from "./ConfirmDialog";
import { RestoreDownload } from "./RestoreDownload";
import styles from "./UpdateCard.module.css";

/** "net=ip net2=ip2" from the updater as plain addresses. */
const stripNet = (value: string) =>
  value
    .split(" ")
    .map((part) => part.slice(part.indexOf("=") + 1))
    .join(", ");

/** How long a changed macvlan address stays flagged after an update. */
const IP_NOTE_MS = 7 * 24 * 60 * 60 * 1000;
/** How often to poll progress while an update runs. */
const POLL_MS = 2_000;
/** Max age of updater progress that counts as still running. */
const RESUME_WINDOW_MS = 15 * 60 * 1000;
/** Per-request timeout while polling. */
const POLL_TIMEOUT_MS = 4_000;
/** Done without the updater's word after this long on the new version. */
const VERIFY_FALLBACK_MS = 150_000;
/** Countdown between "done" and the reload into the new version. */
const RELOAD_SECS = 3;

/** Focus view steps, in order. */
const STEPS = ["backup", "pull", "restart", "verify", "reload"] as const;

/** Sidecar / local phase → step index. */
function stepOf(phase: string): number {
  switch (phase) {
    case "backup":
      return 0;
    case "recreating":
    case "restarting":
      return 2;
    case "verifying":
      return 3;
    default:
      return 1;
  }
}

type Flow =
  | { kind: "idle" }
  | { kind: "dialog" }
  | { kind: "running"; from: string; to: string; started: boolean }
  | { kind: "done"; to: string }
  | { kind: "failed"; message: string; to?: string };

/** The update section on the System page: it checks GitHub, shows a new release
 *  nicely, and runs a one-click update (backup → pull → recreate) via the updater
 *  sidecar — or the guided command when no sidecar is present. The sidecar prunes
 *  old images on its own, keeping the new version and its predecessor, so there is
 *  nothing to clean up here. Admin-only; mounted only for admins. */
export function UpdateCard() {
  const { t, locale } = useI18n();
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [flow, setFlow] = useState<Flow>({ kind: "idle" });
  const [backupPath, setBackupPath] = useState("");
  const [dialogError, setDialogError] = useState<string | null>(null);

  // Cluster awareness: on a primary in a cluster the one-click update becomes a
  // rolling cluster update; a follower manages updates from the primary instead.
  const [ha, setHa] = useState<HaStatus | null>(null);
  // `haLoaded` becomes true once the HA status has resolved (success or failure),
  // so we never offer an update action while it is still unknown whether this is
  // a standalone node, a cluster primary or a follower — a click in that window
  // would otherwise start the wrong (single-node) update.
  const [haLoaded, setHaLoaded] = useState(false);
  const [clusterDialog, setClusterDialog] = useState(false);
  const inCluster = (ha?.peers.length ?? 0) > 0;
  const isPrimary = ha?.isPrimary ?? true;
  const clusterMode = inCluster && isPrimary;
  const isFollower = inCluster && !isPrimary;
  const cluster = useClusterUpdate(clusterMode);

  useEffect(() => {
    const controller = new AbortController();
    let active = true;
    api
      .haStatus(controller.signal)
      .then((status) => {
        if (active) setHa(status);
      })
      .catch(() => {
        /* No HA status just means we treat this as a standalone node. */
      })
      .finally(() => {
        if (active) setHaLoaded(true);
      });
    return () => {
      active = false;
      controller.abort();
    };
  }, []);

  // Hinweis „Updater erneuern" offen: Status alle 20 s nachladen (ohne GitHub),
  // damit er nach dem Befehl von selbst verschwindet.
  const hintOpen =
    !!info &&
    flow.kind === "idle" &&
    updaterNeed({
      key: "self",
      present: info.updaterPresent,
      selfUpdate: info.updaterSelfUpdate,
      unraid: info.unraid,
    }) !== null;
  useEffect(() => {
    if (!hintOpen) return;
    const controller = new AbortController();
    const timer = window.setInterval(() => {
      api
        .getUpdate(controller.signal)
        .then((next) => setInfo(next))
        .catch(() => {
          /* nächster Versuch */
        });
    }, 20_000);
    return () => {
      window.clearInterval(timer);
      controller.abort();
    };
  }, [hintOpen]);

  // Load the cached status once on mount, then trigger a fresh check if the
  // cached result is stale — arriving on the System page should always show
  // the current state of the world, not whatever the last background tick
  // happened to find. Stale means: never checked, or checked more than five
  // minutes ago, so navigating back and forth within one sitting does not
  // hammer the GitHub endpoint on every visit.
  useEffect(() => {
    const controller = new AbortController();
    api
      .getUpdate(controller.signal)
      .then((next) => {
        setInfo(next);
        setBackupPath(next.defaultBackupPath);
        // Update still running from an earlier visit: pick it up again.
        const live = next.progress;
        if (
          live &&
          (live.phase === "checking" || live.phase === "pulling" || live.phase === "recreating") &&
          live.targetVersion &&
          live.targetVersion !== next.currentVersion &&
          live.updatedAtMs !== undefined &&
          Date.now() - live.updatedAtMs < RESUME_WINDOW_MS
        ) {
          startClickMs.current = live.updatedAtMs;
          setPhase(live.phase === "checking" ? "pulling" : live.phase);
          setFlow({ kind: "running", from: next.currentVersion, to: live.targetVersion, started: true });
          return;
        }
        const stale =
          next.checkedAtMs === undefined ||
          Date.now() - next.checkedAtMs > 5 * 60 * 1000;
        if (stale && !controller.signal.aborted) {
          recheck();
        }
      })
      .catch(() => {
        /* The System page already surfaces an unreachable backend. */
      });
    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Switching the release channel is per node (never synced) and refreshes the
  // available-update view against the newly selected channel.
  const [channelBusy, setChannelBusy] = useState(false);
  async function pickChannel(channel: UpdateChannel) {
    if (channelBusy || info?.channel === channel) return;
    setChannelBusy(true);
    try {
      const next = await api.setUpdateChannel(channel);
      setInfo(next);
      setBackupPath(next.defaultBackupPath);
    } catch {
      /* Leave the previous state; the error field carries the reason. */
    } finally {
      setChannelBusy(false);
    }
  }

  async function recheck() {
    setChecking(true);
    try {
      const next = await api.checkUpdate();
      setInfo(next);
      setBackupPath(next.defaultBackupPath);
    } catch {
      /* Leave the previous state; the error field carries the reason. */
    } finally {
      setChecking(false);
    }
  }

  // While an update runs, poll the light status endpoint. The justdns container
  // restarts mid-flight, so fetches fail transiently — that is the "restarting"
  // state, not an error. Completion is the new version coming up, or the sidecar
  // reporting done/failed.
  const running = flow.kind === "running";
  const polling = flow.kind === "running" && flow.started;
  const [phase, setPhase] = useState<string>("pulling");
  // Failure keeps the step it happened in.
  const [failedStep, setFailedStep] = useState(0);
  const startClickMs = useRef(0);
  const phaseRef = useRef(phase);
  phaseRef.current = phase;
  const flowRef = useRef(flow);
  flowRef.current = flow;

  useEffect(() => {
    if (!polling) return;
    let active = true;
    let timer = 0;
    let sawRecreate = false;
    let verifySince = 0;
    // Only progress written for this run counts; status.json is never cleared.
    const ours = (progress: UpdateProgress | undefined, to: string): UpdateProgress | undefined => {
      if (!progress) return undefined;
      if (progress.targetVersion && progress.targetVersion !== to) return undefined;
      if (progress.updatedAtMs !== undefined && progress.updatedAtMs < startClickMs.current - 5_000) return undefined;
      return progress;
    };
    // Steps only move forward.
    const advance = (next: string) =>
      setPhase((prev) => (stepOf(next) >= stepOf(prev) ? next : prev));
    const tick = async () => {
      let status: UpdateStatus | null = null;
      try {
        status = await api.updateStatus(AbortSignal.timeout(POLL_TIMEOUT_MS));
      } catch {
        // Backend gone mid-restart.
        if (active && sawRecreate) advance("restarting");
      }
      if (!active) return;
      const current = flowRef.current;
      if (current.kind !== "running") return;
      if (status) {
        const progress = ours(status.progress, current.to);
        if (progress?.phase === "failed" || progress?.phase === "rolled_back") {
          setFailedStep(stepOf(phaseRef.current));
          setFlow({
            kind: "failed",
            message:
              progress.phase === "rolled_back"
                ? t("update.focus.rolledBack")
                : t("update.phase.failed", { message: progress.message ?? "" }),
            to: current.to,
          });
          return;
        }
        if (status.currentVersion === current.to) {
          // Updater health check (about 30 s) decides; fallback after a while.
          if (!verifySince) verifySince = Date.now();
          advance("verifying");
          if (progress?.phase === "done" || Date.now() - verifySince > VERIFY_FALLBACK_MS) {
            setFlow({ kind: "done", to: current.to });
            return;
          }
        } else if (progress?.phase === "recreating") {
          sawRecreate = true;
          advance("recreating");
        } else if (progress?.phase === "pulling") {
          advance("pulling");
        }
      }
      timer = window.setTimeout(() => void tick(), POLL_MS);
    };
    timer = window.setTimeout(() => void tick(), POLL_MS);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [polling, t]);

  // Update done: count down, then load the new UI once.
  const done = flow.kind === "done";
  const [reloadIn, setReloadIn] = useState(RELOAD_SECS);
  const reloading = useRef(false);
  const reloadOnce = useCallback(() => {
    if (reloading.current) return;
    reloading.current = true;
    void reloadToNewVersion();
  }, []);
  useEffect(() => {
    if (!done) return;
    setReloadIn(RELOAD_SECS);
    const timer = window.setInterval(() => setReloadIn((left) => Math.max(0, left - 1)), 1000);
    return () => window.clearInterval(timer);
  }, [done]);
  useEffect(() => {
    if (done && reloadIn === 0) reloadOnce();
  }, [done, reloadIn, reloadOnce]);

  // Focus view: step index and per-step times.
  const step = flow.kind === "done" ? 4 : flow.kind === "failed" ? failedStep : stepOf(phase);
  const [focusOpen, setFocusOpen] = useState(false);
  const focusActive = running || ((done || flow.kind === "failed") && focusOpen);
  const stepTimes = useStepTimes(step, focusActive);

  // Dialog focus handling like Modal: focus in, Escape closes, Tab trapped,
  // focus back to the trigger on close.
  const dialogOpen = flow.kind === "dialog";
  const dialogRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!dialogOpen) return;
    const restoreTo = document.activeElement as HTMLElement | null;
    focusFirst(dialogRef.current);
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        setFlow((cur) => (cur.kind === "dialog" ? { kind: "idle" } : cur));
        return;
      }
      const node = dialogRef.current;
      if (node && trapTab(node, event)) event.preventDefault();
    }
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      restoreTo?.focus();
    };
  }, [dialogOpen]);

  const openDialog = useCallback(() => {
    setDialogError(null);
    setFlow({ kind: "dialog" });
  }, []);

  async function startUpdate() {
    if (!info?.latestVersion) return;
    setDialogError(null);
    // Ein zu alter Stand geht zuerst auf die geprüfte Zwischenstufe; der Server
    // setzt das ohnehin durch, die Anzeige nennt dasselbe Ziel.
    const target = { from: info.currentVersion, to: info.nextStep?.trim() || info.latestVersion };
    // Backup runs inside the start call.
    startClickMs.current = Date.now();
    setPhase("backup");
    setFocusOpen(true);
    setFlow({ kind: "running", ...target, started: false });
    try {
      await api.startUpdate(backupPath);
      setPhase("pulling");
      setFlow({ kind: "running", ...target, started: true });
    } catch (error) {
      setFocusOpen(false);
      setFlow({ kind: "dialog" });
      setDialogError(
        error instanceof ApiError ? error.message : t("common.unknownError"),
      );
    }
  }

  // The cluster path (primary in a cluster): check for a release first, then a
  // password-confirmed rolling update driven by the shared hook.
  async function openClusterDialog() {
    cluster.clearError();
    const next = await cluster.check();
    if (next) {
      setInfo(next);
      setBackupPath(next.defaultBackupPath);
      if (!next.updateAvailable) return; // Card now shows "up to date".
    }
    setClusterDialog(true);
  }
  function closeClusterDialog() {
    setClusterDialog(false);
  }
  async function confirmCluster() {
    if (await cluster.start()) closeClusterDialog();
  }

  // A follower manages updates from the primary; never a local one-click update.
  if (isFollower) {
    return (
      <section className={styles.card} aria-label={t("update.cardTitle")}>
        <div className={styles.head}>
          <h2 className={styles.title}>{t("update.cardTitle")}</h2>
        </div>
        <p className={styles.note}>
          {t("update.manageOnPrimary")}
          {ha?.primaryUrl ? (
            <>
              {" "}
              <a
                className={styles.releaseLink}
                href={ha.primaryUrl}
                target="_blank"
                rel="noreferrer noopener"
              >
                {ha.primaryUrl}
              </a>
            </>
          ) : null}
        </p>
        {info && (
          <UpdaterHint
            nodes={[
              {
                key: "self",
                present: info.updaterPresent,
                selfUpdate: info.updaterSelfUpdate,
                containerId: info.containerId,
                unraid: info.unraid,
                dataDir: info.defaultBackupPath.split("/backups/")[0] || "/data",
              },
            ]}
          />
        )}
      </section>
    );
  }

  if (!info) return null;

  // The instance's real data directory, read off the suggested backup path, so
  // the hint is accurate even when JUSTDNS_DATA_DIR is not the default /data.
  const dataDir = info.defaultBackupPath.split("/backups/")[0] || "/data";

  const selfHint = {
    key: "self",
    present: info.updaterPresent,
    selfUpdate: info.updaterSelfUpdate,
    containerId: info.containerId,
    unraid: info.unraid,
    dataDir,
  };

  const lastChecked = info.checkedAtMs
    ? new Date(info.checkedAtMs).toLocaleString(locale)
    : t("update.never");

  const focusTarget =
    flow.kind === "running" || flow.kind === "done" ? flow.to : flow.kind === "failed" ? flow.to : undefined;
  const segments: FocusSegment[] = STEPS.map((key, i) => {
    const state =
      flow.kind === "failed" && i === step
        ? "failed"
        : i < step || (flow.kind === "done" && i <= step)
          ? "done"
          : i === step
            ? "now"
            : "todo";
    const start = stepTimes[i];
    const end = stepTimes[i + 1];
    return {
      key,
      label: t(`update.focus.step.${key}` as MessageKey),
      state,
      detail: state === "done" && start !== undefined && end !== undefined ? shortDuration(end - start) : undefined,
    };
  });

  // The guided fallback command for an install without the sidecar. Takes the
  // tested step, not the newest release: by hand the same chain applies.
  // Was dieser Knoten wirklich installiert: die geprüfte Stufe, sonst das neueste
  // Release. Ein Cluster-Update nimmt das Ziel des ältesten Knotens, das der
  // Server ausrechnet — es kann unter der Stufe dieses Knotens liegen.
  const installTarget = info.nextStep?.trim() || info.latestVersion || "";
  const clusterTarget = info.clusterNextStep?.trim() || installTarget;
  const targetIsPrerelease = /-rc\d+$/.test(installTarget);
  const changelog = locale === "de" ? (info.releaseNotesDe ?? info.releaseNotes) : info.releaseNotes;
  const manualCommand = installTarget
    ? `cd /opt/justdns && sed -i 's/^JUSTDNS_TAG=.*/JUSTDNS_TAG=${installTarget}/' .env && docker compose pull justdns && docker compose up -d justdns`
    : "";

  return (
    <section className={styles.card} aria-label={t("update.cardTitle")}>
      <div className={styles.head}>
        <h2 className={styles.title}>{t("update.cardTitle")}</h2>
        <button
          type="button"
          className={styles.recheck}
          onClick={recheck}
          disabled={checking || flow.kind === "running"}
        >
          {checking ? t("update.checking") : t("update.recheck")}
        </button>
      </div>

      {/* Release channel: stable (default) or beta, chosen per node. */}
      <div className={styles.channel}>
        <span className={styles.channelLabel}>{t("update.channelLabel")}</span>
        <div
          className={styles.channelCards}
          role="radiogroup"
          aria-label={t("update.channelLabel")}
        >
          {(["stable", "beta"] as const).map((ch) => {
            const active = info.channel === ch;
            return (
              <button
                key={ch}
                type="button"
                role="radio"
                aria-checked={active}
                className={`${styles.channelCard} ${active ? styles.channelActive : ""}`}
                onClick={() => pickChannel(ch)}
                disabled={channelBusy || flow.kind === "running"}
              >
                <span className={styles.channelName}>
                  {t(ch === "stable" ? "update.channelStable" : "update.channelBeta")}
                  {active ? (
                    <span className={styles.channelBadge}>{t("update.channelActive")}</span>
                  ) : null}
                </span>
                <span className={styles.channelDesc}>
                  {t(
                    ch === "stable"
                      ? "update.channelStableDesc"
                      : "update.channelBetaDesc",
                  )}
                </span>
              </button>
            );
          })}
        </div>
        {info.channel === "beta" ? (
          <p className={styles.channelWarn} role="note">
            {t("update.channelBetaWarn")}
          </p>
        ) : null}
        {info.progress?.phase === "done" &&
        info.progress.ipBefore &&
        info.progress.ipAfter &&
        info.progress.updatedAtMs !== undefined &&
        Date.now() - info.progress.updatedAtMs < IP_NOTE_MS ? (
          <p className={styles.channelBlock} role="note">
            {t("update.ipChanged", {
              before: stripNet(info.progress.ipBefore),
              after: stripNet(info.progress.ipAfter),
            })}
          </p>
        ) : null}
        {info.channel === "beta" && targetIsPrerelease && info.updaterPresent && !info.updaterRcCapable && info.updaterSelfUpdate !== false ? (
          <p className={styles.channelBlock} role="alert">
            {t("update.updaterTooOld")}
          </p>
        ) : null}
      </div>

      {flow.kind === "idle" && <UpdaterHint nodes={[selfHint]} />}

      {/* Running / done / failed take over the body; otherwise the status. */}
      {flow.kind === "running" ? (
        <div className={styles.progress} role={focusActive ? undefined : "status"} aria-live={focusActive ? undefined : "polite"}>
          <span className={styles.spinner} aria-hidden="true" />
          <div>
            <strong className={styles.progressTitle}>{t("update.progressTitle")}</strong>
            <span className={styles.progressPhase}>
              {t(`update.phase.${phase}` as "update.phase.pulling")}
            </span>
          </div>
        </div>
      ) : flow.kind === "done" ? (
        <div className={styles.done} role={focusActive ? undefined : "status"}>
          {t("update.phase.done", { version: flow.to })}
        </div>
      ) : flow.kind === "failed" ? (
        <div className={styles.failed} role={focusActive ? undefined : "alert"}>
          {flow.message}
        </div>
      ) : info.error && !info.latestVersion ? (
        <p className={styles.note}>{t("update.checkFailed", { error: info.error })}</p>
      ) : info.updateAvailable && info.latestVersion ? (
        <>
          <div className={styles.available}>
            <span className={styles.badge}>{t("update.available", { version: info.latestVersion })}</span>
            {installTarget && installTarget !== info.latestVersion ? (
              <span className={styles.badge}>{t("update.stepBadge", { version: installTarget })}</span>
            ) : null}
            <span className={styles.current}>
              {t("update.currentIs", { version: info.currentVersion })}
            </span>
          </div>
          {installTarget && installTarget !== info.latestVersion ? (
            <p className={styles.note}>
              {t("update.stepFirst", { latest: info.latestVersion, step: installTarget })}
            </p>
          ) : null}
          {clusterTarget !== installTarget ? (
            <p className={styles.note}>
              {t("update.stepCluster", { step: clusterTarget })}
            </p>
          ) : null}
          {changelog ? (
            <div className={styles.changelog}>
              <span className={styles.changelogTitle}>{t("update.changelogTitle")}</span>
              <pre className={styles.changelogBody}>{changelog}</pre>
            </div>
          ) : null}
          <div className={styles.actions}>
            <button
              type="button"
              className={styles.update}
              onClick={clusterMode ? openClusterDialog : openDialog}
              disabled={!haLoaded || (clusterMode && (cluster.checking || cluster.running))}
            >
              {clusterMode
                ? cluster.checking
                  ? t("update.checking")
                  : t("update.updateCluster")
                : t("update.updateButton")}
            </button>
            {info.releaseUrl ? (
              <a
                className={styles.releaseLink}
                href={info.releaseUrl}
                target="_blank"
                rel="noreferrer noopener"
              >
                {t("update.openRelease")}
              </a>
            ) : null}
          </div>
        </>
      ) : (
        <p className={styles.note}>
          {t("update.upToDate")} · {t("update.currentIs", { version: info.currentVersion })}
        </p>
      )}

      {clusterMode && cluster.error ? (
        <p className={styles.note} role="alert">{cluster.error}</p>
      ) : null}

      {clusterMode && cluster.state && cluster.state.phase !== "idle" ? (
        <ClusterUpdateProgress state={cluster.state} />
      ) : null}

      <p className={styles.checked}>{t("update.lastChecked", { time: lastChecked })}</p>
      {info.rateLimitedUntilMs ? (
        <p className={styles.note}>
          {t("update.rateLimited", {
            time: new Date(info.rateLimitedUntilMs).toLocaleTimeString(locale, {
              hour: "2-digit",
              minute: "2-digit",
            }),
          })}
        </p>
      ) : null}

      {focusActive && focusTarget ? (
        <UpdateFocus
          scope="node"
          badge={info.channel === "beta" ? "Beta" : undefined}
          target={focusTarget}
          segments={segments}
          kicker={t("update.focus.stepKicker")}
          current={step + 1}
          currentLabel={t(`update.focus.now.${STEPS[step]}` as MessageKey)}
          hint={t(`update.focus.typical.${STEPS[step]}` as MessageKey)}
          startedMs={stepTimes[0] ?? Date.now()}
          stepStartedMs={stepTimes[step]}
          outcome={
            flow.kind === "done"
              ? { kind: "done", reloadInSecs: reloadIn }
              : flow.kind === "failed"
                ? { kind: "failed", message: flow.message }
                : { kind: "running" }
          }
          note={t("update.focus.noteSingle")}
          onReloadNow={reloadOnce}
          onClose={() => setFocusOpen(false)}
          pillText={t("update.focus.pill", { n: step + 1, total: STEPS.length })}
        >
          <FocusBox
            title={t("update.focus.thisNode")}
            summary={t("update.focus.stepOf", { n: step + 1, total: STEPS.length })}
          >
            <FocusSteps steps={segments} />
          </FocusBox>
        </UpdateFocus>
      ) : null}

      {clusterMode ? <ClusterUpdateFocus cluster={cluster} channel={info.channel} /> : null}

      {/* The pre-update dialog: one-click (sidecar) or the guided command. */}
      {flow.kind === "dialog" && info.latestVersion ? (
        <div
          className={styles.overlay}
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) setFlow({ kind: "idle" });
          }}
        >
          <div ref={dialogRef} className={styles.dialog} role="dialog" aria-modal="true" aria-label={t("update.dialogTitle", { version: installTarget })}>
            <h3 className={styles.dialogTitle}>
              {t("update.dialogTitle", { version: installTarget })}
            </h3>

            {info.updaterPresent ? (
              <>
                <p className={styles.dialogIntro}>{t("update.dialogIntro")}</p>
                <label className={styles.field}>
                  <span className={styles.fieldLabel}>{t("update.backupPathLabel")}</span>
                  <input
                    className={styles.input}
                    value={backupPath}
                    onChange={(event) => setBackupPath(event.target.value)}
                    spellCheck={false}
                  />
                  <span className={styles.fieldHint}>
                    {t("update.backupPathHint", { dir: dataDir })}
                  </span>
                </label>
                <RestoreDownload />
                {dialogError ? <p className={styles.dialogError}>{dialogError}</p> : null}
                <div className={styles.dialogActions}>
                  <button type="button" className={styles.cancel} onClick={() => setFlow({ kind: "idle" })}>
                    {t("update.cancel")}
                  </button>
                  <button
                    type="button"
                    className={styles.update}
                    onClick={startUpdate}
                  >
                    {t("update.start")}
                  </button>
                </div>
              </>
            ) : (
              <>
                <p className={styles.dialogIntro}>{t("update.manualTitle")}</p>
                <p className={styles.dialogIntro}>{t("update.manualIntro")}</p>
                <pre className={styles.command}>{manualCommand}</pre>
                <p className={styles.fieldHint}>{t("update.manualHint")}</p>
                <RestoreDownload />
                {dialogError ? <p className={styles.dialogError}>{dialogError}</p> : null}
                <div className={styles.dialogActions}>
                  <button type="button" className={styles.cancel} onClick={() => setFlow({ kind: "idle" })}>
                    {t("update.cancel")}
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      ) : null}

      {clusterDialog && info.latestVersion ? (
        <ConfirmDialog
          title={t("update.dialogTitle", { version: clusterTarget })}
          body={t("ha.cluster.updateBody")}
          details={
            <>
              <p className={styles.dialogWarn} role="alert">
                <span className={styles.dialogWarnIcon} aria-hidden="true" />
                {t("update.cluster.warnDialog")}
              </p>
              <RestoreDownload />
              {cluster.error && (
                <p className={styles.dialogError} role="alert">{cluster.error}</p>
              )}
            </>
          }
          confirmLabel={t("update.updateCluster")}
          cancelLabel={t("update.cancel")}
          busy={cluster.busy}
          onConfirm={confirmCluster}
          onCancel={closeClusterDialog}
        />
      ) : null}

    </section>
  );
}
