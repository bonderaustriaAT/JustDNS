// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef, useState } from "react";

import type { ClusterNodePhase, UpdateChannel } from "../lib/api";
import { useI18n } from "../lib/i18n";
import { reloadToNewVersion } from "../lib/swUpdate";
import {
  CLUSTER_NODE_PHASE_KEY,
  clusterNodeErrorText,
  clusterNodeWaitText,
  type ClusterUpdate,
} from "../lib/useClusterUpdate";
import { FocusBox, FocusNodes, UpdateFocus, type SegmentState } from "./UpdateFocus";

const NODE_STATE: Record<ClusterNodePhase, SegmentState> = {
  pending: "todo",
  checking: "now",
  updating: "now",
  restarting: "now",
  healthy: "done",
  skipped: "done",
  failed: "failed",
};

/** Hostname of a node URL, without port. */
function hostOf(label: string): string {
  try {
    return new URL(label).hostname || label;
  } catch {
    return label;
  }
}

/** Ring labels stay short. */
function shortLabel(label: string): string {
  return label.length > 14 ? `${label.slice(0, 13)}…` : label;
}

/** Focus view for a rolling cluster update: one ring segment per node. Shows
 *  once a run is seen in this tab, stays for the result. */
export function ClusterUpdateFocus({
  cluster,
  channel,
}: {
  cluster: ClusterUpdate;
  channel?: UpdateChannel;
}) {
  const { t } = useI18n();
  const { state, running } = cluster;
  const [shown, setShown] = useState(false);
  const runStart = useRef<number | null>(null);
  const startedMs = useRef<number | null>(null);
  const nodeStart = useRef<Record<string, number>>({});

  useEffect(() => {
    if (!running) return;
    setShown(true);
    const key = state?.startedAtMs ?? null;
    if (startedMs.current === null || key !== runStart.current) {
      runStart.current = key;
      startedMs.current = key ?? Date.now();
      nodeStart.current = {};
    }
  }, [running, state?.startedAtMs]);

  if (!shown || !state || state.nodes.length === 0) return null;

  // "done" = primary handed its update to the sidecar, restart still ahead.
  // The hook reloads once the new version answers.
  const handedOff = state.phase === "done" || state.phase === "idle";
  const aborted = state.phase === "aborted";
  const stateOf = (node: (typeof state.nodes)[number]): SegmentState => {
    if (handedOff && node.isPrimary && node.phase !== "failed") return "now";
    if (aborted && (node.phase === "checking" || node.phase === "updating" || node.phase === "restarting")) return "failed";
    return NODE_STATE[node.phase];
  };
  const statusOf = (node: (typeof state.nodes)[number]): string => {
    if (handedOff && node.isPrimary && node.phase !== "failed") return t("ha.cluster.node.restarting");
    const label = aborted && stateOf(node) === "failed" ? t("ha.cluster.node.failed") : t(CLUSTER_NODE_PHASE_KEY[node.phase]);
    const wait = clusterNodeWaitText(node, state.nowMs, t);
    if (wait) return `${label}${wait}`;
    if (node.hint === "addressChanged") return `${label}: ${clusterNodeErrorText(node, t)}`;
    return node.hint ? label : node.error ? `${label}: ${node.error}` : label;
  };

  // Primary last, as the rollout runs.
  const nodes = [...state.nodes].sort((a, b) => Number(a.isPrimary) - Number(b.isPrimary));
  for (const node of nodes) {
    if (stateOf(node) === "now" && nodeStart.current[node.nodeId] === undefined) {
      nodeStart.current[node.nodeId] = Date.now();
    }
  }
  const doneCount = nodes.filter((node) => stateOf(node) === "done").length;
  const active = nodes.find((node) => stateOf(node) === "now");
  const failed = nodes.find((node) => stateOf(node) === "failed");
  const currentIndex = active ? nodes.indexOf(active) : failed ? nodes.indexOf(failed) : Math.min(doneCount, nodes.length - 1);
  const currentNode = nodes[currentIndex];
  const target = state.target ?? "";

  const outcome = aborted
    ? ({
        kind: "failed",
        message:
          (failed && clusterNodeErrorText(failed, t)) ?? state.message ?? t("ha.cluster.phase.aborted"),
      } as const)
    : ({ kind: "running" } as const);

  const currentLabel = !currentNode
    ? ""
    : handedOff && currentNode.isPrimary
      ? t("update.focus.primaryRestarting", { version: target })
      : `${hostOf(currentNode.label)} ${statusOf(currentNode)}`;

  return (
    <UpdateFocus
      scope="cluster"
      badge={channel === "beta" ? "Beta" : undefined}
      target={target}
      segments={nodes.map((node) => ({
        key: node.nodeId,
        label: shortLabel(hostOf(node.label)),
        state: stateOf(node),
      }))}
      kicker={t("update.focus.nodeKicker")}
      current={currentIndex + 1}
      currentLabel={currentLabel}
      startedMs={startedMs.current ?? Date.now()}
      stepStartedMs={active ? nodeStart.current[active.nodeId] : undefined}
      outcome={outcome}
      note={t("update.focus.noteCluster")}
      onReloadNow={() => void reloadToNewVersion()}
      onClose={() => setShown(false)}
      pillText={t("update.focus.pillCluster", { done: doneCount, total: nodes.length })}
    >
      <FocusBox
        title={t("update.focus.cluster")}
        summary={t("update.focus.nodesDone", { done: doneCount, total: nodes.length })}
      >
        <FocusNodes
          nodes={nodes.map((node) => ({
            key: node.nodeId,
            name: hostOf(node.label),
            sub: node.isPrimary ? t("update.focus.primaryLast") : undefined,
            state: stateOf(node),
            status: statusOf(node),
          }))}
        />
      </FocusBox>
    </UpdateFocus>
  );
}
