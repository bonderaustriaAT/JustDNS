// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";

import { api, type ClusterNodePhase, type ClusterUpdateNode, type ClusterUpdatePhase, type ClusterUpdateState, type UpdateInfo } from "./api";
import { reloadToNewVersion } from "./swUpdate";
import { useI18n } from "./i18n";
import type { Vars } from "./i18n";
import type { MessageKey } from "./messages";

/** Overall cluster-update phase → message key. Shared by the HA page and the
 *  System page so both read the rolling update the same way. */
export const CLUSTER_PHASE_KEY: Record<ClusterUpdatePhase, MessageKey> = {
  idle: "ha.cluster.phase.idle",
  running: "ha.cluster.phase.running",
  updatingPrimary: "ha.cluster.phase.updatingPrimary",
  done: "ha.cluster.phase.done",
  aborted: "ha.cluster.phase.aborted",
};

/** Per-node cluster-update phase → message key. */
export const CLUSTER_NODE_PHASE_KEY: Record<ClusterNodePhase, MessageKey> = {
  pending: "ha.cluster.node.pending",
  checking: "ha.cluster.node.checking",
  updating: "ha.cluster.node.updating",
  restarting: "ha.cluster.node.restarting",
  healthy: "ha.cluster.node.healthy",
  skipped: "ha.cluster.node.skipped",
  failed: "ha.cluster.node.failed",
};

/** Text for a node's error: known cause translated, else the server text. */
export function clusterNodeErrorText(
  node: ClusterUpdateNode,
  t: (key: MessageKey, vars?: Vars) => string,
): string | undefined {
  if (node.hint === "noUpdater") return t("ha.cluster.hint.noUpdater");
  if (node.hint === "updaterNoRc") return t("ha.cluster.hint.updaterNoRc");
  if (node.hint === "updateFailed") {
    const reason = (node.error ?? "").replace(/^the update failed on this node: /, "");
    return t("ha.cluster.hint.updateFailed", { reason });
  }
  if (node.hint === "timeout") return t("ha.cluster.hint.timeout");
  if (node.hint === "precheck") {
    const reason = (node.error ?? "")
      .replace(/^pre-update check failed: /, "")
      .replace(/; nothing was updated$/, "");
    return t("ha.cluster.hint.precheck", { reason });
  }
  if (node.hint === "addressChanged") {
    return t("ha.cluster.hint.addressChanged", { from: node.seenFrom ?? "?" });
  }
  return node.error;
}

/** Remaining wait for a restarting node as ", …", "" when none. `now` is the
 *  server time of the last status answer. */
export function clusterNodeWaitText(
  node: ClusterUpdateNode,
  now: number | undefined,
  t: (key: MessageKey, vars?: Vars) => string,
): string {
  if (node.phase !== "restarting" || !node.waitUntilMs) return "";
  const minutes = Math.max(1, Math.ceil((node.waitUntilMs - (now ?? Date.now())) / 60_000));
  return `, ${t("ha.cluster.node.waitLeft", { minutes })}`;
}

/** How often to poll the cluster-update status while a run is active. */
const POLL_MS = 3_000;
/** Pause between "done" and the reload into the new version. */
const RELOAD_DELAY_MS = 2_500;

/** The shared cluster-update flow: the live run state, a backup password typed
 *  twice (so a typo in a non-recoverable password is caught), a background
 *  update check, and the start call. Drives the panel on the Hochverfügbarkeit
 *  page and the "Cluster aktualisieren" button on the System page from one place,
 *  so the two never drift apart. */
export interface ClusterUpdate {
  /** The latest run state (or `null` until the first fetch). */
  state: ClusterUpdateState | null;
  /** Whether a run is active right now (so callers can disable the trigger). */
  running: boolean;
  /** A background update check is in flight. */
  checking: boolean;
  /** Force a fresh GitHub check; returns the info so the caller can decide
   *  whether to open the password dialog. Returns `null` on failure. */
  check: (signal?: AbortSignal) => Promise<UpdateInfo | null>;
  /** The start call is in flight. */
  busy: boolean;
  /** The last start/error message, if any. */
  error: string | null;
  clearError: () => void;
  /** Start the rolling cluster update with the typed password. No-op (returns
   *  `false`) unless `valid`; returns `true` once the start call succeeds. */
  start: () => Promise<boolean>;
}

/**
 * @param enabled Whether this node is (or might be) a cluster. When `false` the
 *   hook makes no cluster-status request, so a standalone install never hits the
 *   HA endpoint. The caller flips it to `true` once it knows it is in a cluster.
 */
export function useClusterUpdate(enabled = true): ClusterUpdate {
  const { t } = useI18n();
  const [state, setState] = useState<ClusterUpdateState | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // One fetch to pick up a run already in progress (or the last result) — only
  // once the caller says this is a cluster, so a standalone node stays quiet.
  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    api
      .haClusterUpdateStatus(controller.signal)
      .then(setState)
      .catch(() => {
        // Transient — keep whatever we have.
      });
    return () => controller.abort();
  }, [enabled]);

  const running = state?.phase === "running" || state?.phase === "updatingPrimary";

  // A run seen in this tab finished: load the new UI. An old "done" from the
  // first fetch does not trigger it. Idle after a seen run = primary restarted
  // with fresh state.
  const sawRunning = useRef(false);
  const finished = state?.phase === "done" || (sawRunning.current && state?.phase === "idle");
  useEffect(() => {
    if (running) sawRunning.current = true;
    if (!finished || !sawRunning.current) return;
    const timer = window.setTimeout(() => {
      sawRunning.current = false;
      void reloadToNewVersion();
    }, RELOAD_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [running, finished]);

  // Poll only while a run is active, so an idle, done or aborted panel does not
  // keep hitting the server. Starting a run flips `running`, which restarts this.
  useEffect(() => {
    if (!running) return;
    const controller = new AbortController();
    const timer = setInterval(() => {
      api
        .haClusterUpdateStatus(controller.signal)
        .then(setState)
        .catch(() => {
          // Transient (e.g. the primary restarting at the end) — keep the last state.
        });
    }, POLL_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [running]);

  const clearError = useCallback(() => setError(null), []);

  const check = useCallback<ClusterUpdate["check"]>(async () => {
    setChecking(true);
    try {
      return await api.checkUpdate();
    } catch {
      return null;
    } finally {
      setChecking(false);
    }
  }, []);

  const start = useCallback(async (): Promise<boolean> => {
    setBusy(true);
    setError(null);
    try {
      setState(await api.haClusterUpdate());
      return true;
    } catch (err) {
      const message = err instanceof Error ? err.message : "";
      setError(
        message.includes("updater sidecar is not running")
          ? t("ha.cluster.hint.noUpdater")
          : message.includes("too old for pre-release")
            ? t("ha.cluster.hint.updaterNoRc")
            : message || t("ha.cluster.updateFailed"),
      );
      return false;
    } finally {
      setBusy(false);
    }
  }, [t]);

  return {
    state,
    running,
    checking,
    check,
    busy,
    error,
    clearError,
    start,
  };
}
