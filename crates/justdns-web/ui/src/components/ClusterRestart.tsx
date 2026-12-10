// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useMemo, useState } from "react";

import { api, type HaStatus } from "../lib/api";
import { useI18n } from "../lib/i18n";
import { Modal } from "./Modal";
import styles from "./ClusterRestart.module.css";

/** Ein Knoten in der Auswahl. */
interface Row {
  nodeId: string;
  label: string;
  sub: string;
  isSelf: boolean;
  isPrimary: boolean;
  /** Nicht erreichbar: lässt sich nicht neu starten. */
  blocked: boolean;
}

/** Auswahl, welche Knoten neu starten. Steht nur auf der Hauptnode offen; sie
 *  schickt den Neustart an die gewählten Folger und startet selbst zuletzt,
 *  damit die anderen während ihres Neustarts weiter abgleichen können. */
export function ClusterRestart({
  status,
  onClose,
}: {
  status: HaStatus;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [picked, setPicked] = useState<string[]>([]);
  const [sequential, setSequential] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const rows: Row[] = useMemo(() => {
    const host = (url: string) => url.replace(/^[a-z]+:\/\//, "").replace(/\/$/, "");
    const peers: Row[] = status.peers
      .filter((peer) => peer.peerNodeId && peer.peerNodeId !== status.nodeId)
      .map((peer) => ({
        nodeId: peer.peerNodeId as string,
        label: peer.peerNodeId as string,
        sub: [host(peer.url), peer.peerVersion].filter(Boolean).join(" · "),
        isSelf: false,
        isPrimary: peer.peerNodeId === status.primaryNodeId,
        blocked: peer.lastError != null,
      }));
    // Der eigene Knoten steht zuletzt — in dieser Reihenfolge läuft es auch ab.
    peers.push({
      nodeId: status.nodeId,
      label: status.nodeId,
      sub: t("restart.selfSub"),
      isSelf: true,
      isPrimary: true,
      blocked: false,
    });
    return peers;
  }, [status, t]);

  function toggle(row: Row) {
    setPicked((list) =>
      list.includes(row.nodeId) ? list.filter((id) => id !== row.nodeId) : [...list, row.nodeId],
    );
  }

  async function go() {
    setBusy(true);
    setError(null);
    try {
      // Reihenfolge der Liste, nicht die der Klicks: der eigene Knoten zuletzt.
      const nodes = rows.filter((row) => picked.includes(row.nodeId)).map((row) => row.nodeId);
      await api.restart(nodes, sequential);
      onClose();
    } catch (err) {
      setError(err instanceof Error && err.message ? err.message : t("restart.failed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open onClose={onClose} title={t("restart.clusterTitle")} variant="wide">
      <p className={styles.lead}>{t("restart.clusterLead")}</p>

      <ul className={styles.pick}>
        {rows.map((row) => {
          const checked = picked.includes(row.nodeId);
          return (
            <li key={row.nodeId}>
              <button
                type="button"
                className={styles.row}
                data-checked={checked}
                disabled={row.blocked}
                aria-pressed={checked}
                onClick={() => toggle(row)}
              >
                <span className={styles.box} aria-hidden="true">
                  {checked && (
                    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3.4" strokeLinecap="round" strokeLinejoin="round">
                      <path d="M5 13l4 4L19 7" />
                    </svg>
                  )}
                </span>
                <span>
                  <span className={styles.name}>{row.label}</span>
                  <br />
                  <span className={styles.sub}>{row.sub}</span>
                </span>
                <span
                  className={styles.tag}
                  data-kind={row.blocked ? "warn" : row.isPrimary ? "primary" : undefined}
                >
                  {row.blocked
                    ? t("restart.tagUnreachable")
                    : row.isPrimary
                      ? t("restart.tagPrimary")
                      : t("restart.tagFollower")}
                </span>
              </button>
            </li>
          );
        })}
      </ul>

      <div className={styles.mode}>
        <label className={styles.modeRow}>
          <input
            type="radio"
            name="restart-mode"
            checked={sequential}
            onChange={() => setSequential(true)}
          />
          <span>
            <span className={styles.name}>{t("restart.modeSequential")}</span>
            <br />
            <span className={styles.sub}>{t("restart.modeSequentialDesc")}</span>
          </span>
        </label>
        <label className={styles.modeRow}>
          <input
            type="radio"
            name="restart-mode"
            checked={!sequential}
            onChange={() => setSequential(false)}
          />
          <span>
            <span className={styles.name}>{t("restart.modeParallel")}</span>
            <br />
            <span className={styles.sub}>{t("restart.modeParallelDesc")}</span>
          </span>
        </label>
      </div>

      <p className={styles.note}>{t("restart.clusterPrimaryNote")}</p>
      {error && <p className={styles.error}>{error}</p>}

      <div className={styles.foot}>
        <span className={styles.count}>
          {t("restart.clusterCount", { n: picked.length, all: rows.length })}
        </span>
        <button type="button" className={styles.cancel} onClick={onClose} disabled={busy}>
          {t("restart.cancel")}
        </button>
        <button
          type="button"
          className={styles.go}
          onClick={() => void go()}
          disabled={busy || picked.length === 0}
        >
          {picked.length === 1
            ? t("restart.clusterGoOne")
            : t("restart.clusterGo", { n: picked.length })}
        </button>
      </div>
    </Modal>
  );
}
