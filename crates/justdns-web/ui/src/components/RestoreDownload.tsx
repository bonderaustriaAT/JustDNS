// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useState } from "react";

import { downloadRestore } from "../lib/downloadRestore";
import { useI18n } from "../lib/i18n";
import styles from "./RestoreDownload.module.css";

/** Optionale Wiederherstellungsdatei vor einem Update. Passwort nur hier. */
export function RestoreDownload() {
  const { t } = useI18n();
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const mismatch = pw !== "" && pw2 !== "" && pw !== pw2;
  const valid = pw !== "" && pw === pw2;

  async function download() {
    if (!valid) return;
    setBusy(true);
    setError(null);
    try {
      await downloadRestore(pw);
      setDone(true);
    } catch {
      setError(t("update.downloadFailed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <details className={styles.box}>
      <summary className={styles.summary}>{t("update.restoreSummary")}</summary>
      <div className={styles.body}>
        <p className={styles.hint}>{t("update.restoreIntro")}</p>
        <label className={styles.field}>
          <span className={styles.label}>{t("update.backupPasswordLabel")}</span>
          <input
            className={styles.input}
            type="password"
            autoComplete="new-password"
            value={pw}
            onChange={(event) => {
              setPw(event.target.value);
              setDone(false);
            }}
            placeholder={t("update.backupPasswordPlaceholder")}
          />
        </label>
        <label className={styles.field}>
          <span className={styles.label}>{t("update.backupPasswordConfirmLabel")}</span>
          <input
            className={styles.input}
            type="password"
            autoComplete="new-password"
            value={pw2}
            onChange={(event) => {
              setPw2(event.target.value);
              setDone(false);
            }}
            placeholder={t("update.backupPasswordConfirmPlaceholder")}
          />
          <span className={mismatch ? styles.error : styles.hint}>
            {mismatch ? t("update.passwordMismatch") : t("update.backupPasswordHint")}
          </span>
        </label>
        <button
          type="button"
          className={styles.button}
          onClick={download}
          disabled={!valid || busy}
        >
          {done ? t("update.downloadDone") : t("update.downloadRestore")}
        </button>
        {error ? (
          <p className={styles.error} role="alert">
            {error}
          </p>
        ) : null}
      </div>
    </details>
  );
}
