// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useId, useState } from "react";

import { api, apiErrorText, type LocalCaView } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "../pages/JustPort.module.css";
import { ConfirmDialog } from "./ConfirmDialog";

/** The local CA: state, download, renewal, issued leaves. */
export function LocalCaPanel({
  ca,
  canWrite,
  onChanged,
}: {
  ca: LocalCaView;
  canWrite: boolean;
  onChanged: (next: LocalCaView) => void;
}) {
  const { t, locale } = useI18n();
  const ids = useId();
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium" });
  const now = Date.now();
  const root = ca.ca;
  const expired = root !== null && root.notAfterMs <= now;
  const expiring = root !== null && !expired && root.notAfterMs - now < 365 * 86_400_000;

  const rotate = async () => {
    setBusy(true);
    setProblem(null);
    try {
      onChanged(await api.rotateLocalCa());
      setConfirming(false);
    } catch (error) {
      setProblem(apiErrorText(error) ?? t("port.ca.failed"));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className={`${styles.detail} ${styles.caPanel}`} aria-labelledby={`${ids}-title`}>
      <h2 id={`${ids}-title`} className={styles.qTitle}>
        {t("port.ca.title")}
      </h2>
      <p className={styles.kindHint}>{t("port.ca.lead")}</p>
      {root === null ? (
        <div className={styles.foot}>
          <p className={styles.kindHint} data-tone={ca.broken ? "warn" : undefined}>
            {ca.broken ? t("port.ca.broken") : t("port.ca.none")}
          </p>
          {canWrite ? (
            <button type="button" className={styles.primaryButton} onClick={() => void rotate()} disabled={busy}>
              {ca.broken ? t("port.ca.rotate") : t("port.ca.create")}
            </button>
          ) : null}
        </div>
      ) : (
        <>
          {expired || expiring ? (
            <p className={styles.banner} role="alert">
              {expired ? t("port.ca.expired") : t("port.ca.expiring", { date: date.format(new Date(root.notAfterMs)) })}
            </p>
          ) : null}
          <dl className={styles.caFacts}>
            <dt>{t("port.ca.subject")}</dt>
            <dd>{root.subject}</dd>
            <dt>{t("port.ca.validUntil")}</dt>
            <dd>{date.format(new Date(root.notAfterMs))}</dd>
            <dt>{t("port.ca.fingerprint")}</dt>
            <dd className={styles.mono}>{root.fingerprint}</dd>
          </dl>
          <div className={styles.foot}>
            <div className={styles.footRight}>
              <a className={styles.primaryButton} href="/api/justport/local-ca/justdns-ca.crt" download>
                {t("port.ca.download")}
              </a>
              <a className={styles.ghostButton} href="/api/justport/local-ca/justdns-ca.pem" download>
                {t("port.ca.downloadPem")}
              </a>
            </div>
            {canWrite ? (
              <button type="button" className={styles.dangerButton} onClick={() => setConfirming(true)} disabled={busy}>
                {t("port.ca.rotate")}
              </button>
            ) : null}
          </div>
          <details className={styles.caInstall}>
            <summary>{t("port.ca.install")}</summary>
            <ul>
              <li>{t("port.ca.install.windows")}</li>
              <li>{t("port.ca.install.mac")}</li>
              <li>{t("port.ca.install.ios")}</li>
              <li>{t("port.ca.install.android")}</li>
              <li>{t("port.ca.install.linux")}</li>
              <li>{t("port.ca.install.firefox")}</li>
            </ul>
          </details>
          <h3 className={styles.label}>{t("port.ca.leaves")}</h3>
          {ca.leaves.length === 0 ? (
            <p className={styles.kindHint}>{t("port.ca.noLeaves")}</p>
          ) : (
            <ul className={styles.caLeaves}>
              {ca.leaves.map((leaf) => (
                <li key={leaf.host}>
                  <span className={styles.mono}>{leaf.host}</span>
                  <span>{date.format(new Date(leaf.notAfterMs))}</span>
                </li>
              ))}
            </ul>
          )}
          <p className={styles.kindHint}>{t("port.ca.lifetime", { days: ca.maxLeafDays })}</p>
        </>
      )}
      {problem ? (
        <p className={styles.banner} role="alert">
          {problem}
        </p>
      ) : null}
      {confirming ? (
        <ConfirmDialog
          title={t("port.ca.rotateTitle")}
          body={t("port.ca.rotateBody")}
          confirmLabel={t("port.ca.rotate")}
          cancelLabel={t("port.ca.cancel")}
          busy={busy}
          onConfirm={() => void rotate()}
          onCancel={() => setConfirming(false)}
        />
      ) : null}
    </section>
  );
}
