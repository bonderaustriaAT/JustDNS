// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useState } from "react";

import { Modal } from "../components/Modal";
import { api, type PurgeResult } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./LogExport.module.css";
import logStyles from "./Logs.module.css";

/** Wie viele Tage stehen bleiben; 0 = alles weg. */
const SCOPES = [0, 7, 30, 90] as const;
type Scope = (typeof SCOPES)[number];

/** Protokoll loeschen, clusterweit. Nur auf der Hauptnode erreichbar; der
 *  Aufruf geht von dort an jeden Node weiter. */
export function LogPurge({
  open,
  onClose,
  onPurged,
}: {
  open: boolean;
  onClose: () => void;
  /** Nach einem Lauf: die Ansicht neu laden. */
  onPurged: () => void;
}) {
  const { t } = useI18n();
  const [scope, setScope] = useState<Scope>(0);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<PurgeResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Jedes Oeffnen faengt bei der vorsichtigsten Auswahl an.
  useEffect(() => {
    if (!open) return;
    setScope(0);
    setBusy(false);
    setResult(null);
    setError(null);
  }, [open]);

  async function run() {
    setBusy(true);
    setError(null);
    try {
      const res = await api.purgeQueries(scope);
      setResult(res);
      onPurged();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  }

  const pending = result?.nodes.filter((node) => !node.ok) ?? [];

  return (
    <Modal open={open} onClose={onClose} title={t("logs.purge.title")} variant="wide">
      <p className={styles.intro}>{t("logs.purge.intro")}</p>

      {result ? (
        <>
          <p role="status">
            {pending.length === 0
              ? t("logs.purge.doneAll")
              : t("logs.purge.donePending", {
                  nodes: pending.map((node) => node.nodeId).join(", "),
                })}
          </p>
          <div className={styles.actions}>
            <button type="button" className={styles.ghostButton} onClick={onClose}>
              {t("logs.purge.cancel")}
            </button>
          </div>
        </>
      ) : (
        <>
          <div className={logStyles.field} role="group" aria-labelledby="log-purge-scope">
            <span className={logStyles.fieldLabel} id="log-purge-scope">
              {t("logs.purge.scope")}
            </span>
            <div className={logStyles.chips}>
              {SCOPES.map((value) => (
                <button
                  key={value}
                  type="button"
                  className={logStyles.chip}
                  aria-pressed={scope === value}
                  onClick={() => setScope(value)}
                >
                  {value === 0 ? t("logs.purge.all") : t("logs.purge.olderThan", { n: value })}
                </button>
              ))}
            </div>
            <span className={logStyles.fieldHint}>
              {scope === 0 ? t("logs.purge.warnAll") : t("logs.purge.warnDays", { n: scope })}
            </span>
          </div>

          <p className={logStyles.fieldHint}>{t("logs.purge.undo")}</p>

          {error && (
            <p className={styles.error} role="alert">
              {t("logs.purge.failed", { error })}
            </p>
          )}

          <div className={styles.actions}>
            <button type="button" className={styles.ghostButton} onClick={onClose}>
              {t("logs.purge.cancel")}
            </button>
            <button
              type="button"
              className={styles.dangerButton}
              onClick={run}
              disabled={busy}
            >
              {busy ? t("logs.purge.running") : t("logs.purge.confirm")}
            </button>
          </div>
        </>
      )}
    </Modal>
  );
}
