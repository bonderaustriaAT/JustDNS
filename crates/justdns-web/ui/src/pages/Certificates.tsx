// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef, useState } from "react";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { LocalCaPanel } from "../components/LocalCaPanel";
import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import {
  ApiError,
  api,
  apiErrorText,
  type CertListItem,
  type LocalCaView,
  type TlsStatus,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import type { MessageKey } from "../lib/messages";
import { saveBlob } from "../lib/saveBlob";
import styles from "./Certificates.module.css";

/** Erstes Zertifikat einer PEM-Kette als DER: das ist die `.crt`-Form. */
function derOf(pem: string): Blob {
  const begin = pem.indexOf("-----BEGIN CERTIFICATE-----");
  const end = pem.indexOf("-----END CERTIFICATE-----", begin);
  // Ohne beide Marken ist es kein Zertifikat: lieber ein Fehler als eine Datei,
  // die der Browser klaglos speichert und kein Geraet annimmt.
  if (begin < 0 || end < 0) throw new Error("no certificate in PEM");
  const body = pem
    .slice(begin)
    .replace("-----BEGIN CERTIFICATE-----", "")
    .split("-----END CERTIFICATE-----")[0]
    .replace(/\s+/g, "");
  const binary = atob(body);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return new Blob([bytes], { type: "application/x-x509-ca-cert" });
}

/** Certificates within this many days of expiry get a "soon" badge, so an
 *  operator renews before a client starts rejecting the handshake. */
const SOON_DAYS = 30;

/** Die Id des vom Speicher angelegten Standardzertifikats. */
const DEFAULT_CERT_ID = "standard";

/** The feature ids the API reports in `usedBy`, mapped to their label keys. */
const USED_BY_LABEL: Record<string, MessageKey> = {
  dot: "certs.usedDot",
  doh: "certs.usedDoh",
  portal: "certs.usedPortal",
  webUi: "certs.usedWebUi",
  acme: "certs.usedAcme",
  rewrite: "certs.usedRewrite",
  zone: "certs.usedZone",
  port: "certs.usedPort",
};

const KIND_LABEL: Record<CertListItem["kind"], MessageKey> = {
  auto: "certs.kindAuto",
  uploaded: "certs.kindUploaded",
  acme: "certs.kindAcme",
};

/** Format an expiry instant in the active locale, date only. */
function formatExpiry(ms: number, locale: string): string {
  return new Date(ms).toLocaleDateString(locale, {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

/** The add-certificate form: a name plus either "generate a self-signed one" or
 *  "upload a chain and key". Returns the refreshed catalogue to the parent. */
function AddCertificate({ onSaved }: { onSaved: (list: CertListItem[]) => void }) {
  const { t } = useI18n();
  const [mode, setMode] = useState<"generate" | "upload">("generate");
  const [name, setName] = useState("");
  const [hostname, setHostname] = useState("");
  const [cert, setCert] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const canSubmit =
    name.trim() !== "" && (mode === "generate" || (cert.trim() !== "" && key.trim() !== ""));

  async function submit() {
    setBusy(true);
    setError(null);
    try {
      const list =
        mode === "generate"
          ? await api.generateCert(name.trim(), hostname.trim() || undefined)
          : await api.uploadCert(name.trim(), cert, key);
      onSaved(list);
      setName("");
      setHostname("");
      setCert("");
      setKey("");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : t("certs.saveError"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className={styles.addCard} aria-label={t("certs.addTitle")} id="cert-add">
      <div className={styles.addHead}>
        <h2 className={styles.addTitle}>{t("certs.addTitle")}</h2>
        <div className={styles.modeSwitch} role="group" aria-label={t("certs.addTitle")}>
        {(["generate", "upload"] as const).map((m) => (
          <button
            key={m}
            type="button"
            className={styles.modeButton}
            data-active={mode === m || undefined}
            aria-pressed={mode === m}
            onClick={() => setMode(m)}
          >
            {t(m === "generate" ? "certs.modeGenerate" : "certs.modeUpload")}
          </button>
        ))}
        </div>
      </div>

      <label className={styles.field}>
        <span className={styles.fieldLabel}>{t("certs.nameLabel")}</span>
        <input
          className={styles.input}
          type="text"
          value={name}
          placeholder={t("certs.namePlaceholder")}
          onChange={(e) => setName(e.target.value)}
        />
      </label>

      {mode === "generate" ? (
        <label className={styles.field}>
          <span className={styles.fieldLabel}>{t("certs.hostnameLabel")}</span>
          <input
            className={styles.input}
            type="text"
            value={hostname}
            placeholder={t("certs.hostnamePlaceholder")}
            spellCheck={false}
            onChange={(e) => setHostname(e.target.value)}
          />
          <span className={styles.hint}>{t("certs.hostnameHint")}</span>
        </label>
      ) : (
        <>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("certs.certField")}</span>
            <textarea
              className={styles.textarea}
              value={cert}
              rows={4}
              spellCheck={false}
              placeholder="-----BEGIN CERTIFICATE-----"
              onChange={(e) => setCert(e.target.value)}
            />
          </label>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("certs.keyField")}</span>
            <textarea
              className={styles.textarea}
              value={key}
              rows={4}
              spellCheck={false}
              placeholder="-----BEGIN PRIVATE KEY-----"
              onChange={(e) => setKey(e.target.value)}
            />
          </label>
        </>
      )}

      {error ? (
        <p className={styles.formError} role="alert">
          {error}
        </p>
      ) : null}

      <div className={styles.addActions}>
        <button
          type="button"
          className={styles.primaryButton}
          onClick={submit}
          disabled={!canSubmit || busy}
          data-busy={busy || undefined}
        >
          {busy
            ? t("certs.busy")
            : t(mode === "generate" ? "certs.generateButton" : "certs.uploadButton")}
        </button>
      </div>
    </section>
  );
}

/** Dashboard over HTTPS: switch, certificate, optional redirect. Node-local. */
function WebHttpsCard({ certs, onError }: { certs: CertListItem[]; onError: (text: string | null) => void }) {
  const { t } = useI18n();
  const [tls, setTls] = useState<TlsStatus | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    api
      .tls(controller.signal)
      .then(setTls)
      .catch(() => undefined);
    return () => controller.abort();
  }, []);

  // Listener starts within a few seconds of switching on.
  const starting = tls !== null && tls.webHttpsEnabled && !tls.webHttpsRunning && !tls.webHttpsError;
  const tries = useRef(0);
  useEffect(() => {
    if (!starting) {
      tries.current = 0;
      return;
    }
    if (++tries.current > 12) return;
    const timer = window.setTimeout(() => {
      api
        .tls()
        .then(setTls)
        .catch(() => undefined);
    }, 2500);
    return () => window.clearTimeout(timer);
  }, [starting, tls]);

  if (!tls || !tls.available || tls.webHttpsPort === undefined) return null;

  async function save(patch: { enabled?: boolean; certId?: string; redirect?: boolean }) {
    if (!tls) return;
    setBusy(true);
    onError(null);
    try {
      setTls(
        await api.saveTls({
          dotEnabled: tls.dotEnabled,
          dohEnabled: tls.dohEnabled,
          hostname: tls.hostname,
          dotCertId: tls.dotCertId,
          dohCertId: tls.dohCertId,
          webHttpsEnabled: patch.enabled ?? tls.webHttpsEnabled,
          webHttpsCertId: patch.certId ?? tls.webHttpsCertId,
          webHttpsRedirect: patch.redirect ?? tls.webHttpsRedirect,
        }),
      );
    } catch (e) {
      onError(e instanceof ApiError ? e.message : t("certs.saveError"));
    } finally {
      setBusy(false);
    }
  }

  const url = `https://${window.location.hostname}:${tls.webHttpsPort}/`;
  // Leer gespeichert heisst: Standard aus dem Speicher. Der steht in der Liste
  // vorn, darum zeigt die Auswahl ihn an statt eines zweiten Eintrags.
  const storeDefault = certs.find((c) => c.id === DEFAULT_CERT_ID) ?? certs[0];
  const shownCertId = certs.some((c) => c.id === tls.webHttpsCertId)
    ? tls.webHttpsCertId
    : (storeDefault?.id ?? "");
  // Switching the redirect on needs a working HTTPS page first.
  const onHttps = window.location.protocol === "https:";
  const redirectLocked = !tls.webHttpsRedirect && !onHttps;
  const state = tls.webHttpsError
    ? tls.webHttpsError
    : tls.webHttpsRunning
      ? t("certs.webRunning", { port: tls.webHttpsPort })
      : tls.webHttpsEnabled
        ? t("certs.webStarting")
        : t("certs.webStopped");

  return (
    <section className={styles.addCard} aria-label={t("certs.webTitle")}>
      <div className={styles.addHead}>
        <h2 className={styles.addTitle}>{t("certs.webTitle")}</h2>
        <Toggle
          checked={tls.webHttpsEnabled}
          disabled={busy}
          label={t("certs.webOn")}
          onChange={(v) => void save({ enabled: v })}
        />
      </div>
      <p className={styles.hint}>{t("certs.webLead")}</p>
      <p className={styles.hint}>
        {t("certs.webProxyHint", { http: tls.webPort, https: tls.webHttpsPort })}
      </p>
      <div className={styles.webGrid}>
        <label className={styles.field}>
          <span className={styles.fieldLabel}>{t("certs.webCert")}</span>
          <select
            className={styles.input}
            value={shownCertId}
            disabled={busy}
            onChange={(e) => void save({ certId: e.target.value })}
          >
            {certs.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </select>
        </label>
        <div className={styles.webRedirect}>
          <span className={styles.webRedirectText}>
            <span className={styles.fieldLabel}>{t("certs.webRedirect")}</span>
            <span className={styles.hint}>
              {t(redirectLocked ? "certs.webRedirectNeedsHttps" : "certs.webRedirectHint")}
            </span>
          </span>
          <Toggle
            checked={tls.webHttpsRedirect}
            disabled={busy || !tls.webHttpsEnabled || redirectLocked}
            label={t("certs.webRedirect")}
            onChange={(v) => void save({ redirect: v })}
          />
        </div>
      </div>
      <div className={styles.webState} data-state={tls.webHttpsError ? "err" : tls.webHttpsRunning ? "ok" : undefined}>
        <span>{state}</span>
        {tls.webHttpsRunning ? (
          <a className={styles.rowButton} href={url} target="_blank" rel="noreferrer">
            {t("certs.webOpen")}
          </a>
        ) : null}
      </div>
      {tls.webHttpsRunning && !tls.webHttpsReachable ? (
        <p className={styles.banner} role="alert">
          {t("certs.webUnreachable", { port: tls.webHttpsPort })}
        </p>
      ) : null}
      {tls.webHttpsRunning && tls.webHttpsReachable && !onHttps ? (
        <p className={styles.hint}>{t("certs.webPortHint", { port: tls.webHttpsPort })}</p>
      ) : null}
    </section>
  );
}

/** The renew modal: upload a replacement chain and key for one certificate. The
 *  server validates it is currently valid before swapping it in place. */
function RenewModal({
  target,
  onClose,
  onSaved,
}: {
  target: CertListItem;
  onClose: () => void;
  onSaved: (list: CertListItem[]) => void;
}) {
  const { t } = useI18n();
  const [cert, setCert] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    setBusy(true);
    setError(null);
    try {
      const list = await api.renewCert(target.id, cert, key);
      onSaved(list);
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : t("certs.saveError"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open onClose={onClose} title={t("certs.renewTitle")}>
      <p className={styles.modalIntro}>{t("certs.renewIntro", { name: target.name })}</p>
      <label className={styles.field}>
        <span className={styles.fieldLabel}>{t("certs.certField")}</span>
        <textarea
          className={styles.textarea}
          value={cert}
          rows={4}
          spellCheck={false}
          placeholder="-----BEGIN CERTIFICATE-----"
          onChange={(e) => setCert(e.target.value)}
        />
      </label>
      <label className={styles.field}>
        <span className={styles.fieldLabel}>{t("certs.keyField")}</span>
        <textarea
          className={styles.textarea}
          value={key}
          rows={4}
          spellCheck={false}
          placeholder="-----BEGIN PRIVATE KEY-----"
          onChange={(e) => setKey(e.target.value)}
        />
      </label>
      {error ? (
        <p className={styles.formError} role="alert">
          {error}
        </p>
      ) : null}
      <div className={styles.modalActions}>
        <button type="button" className={styles.ghostButton} onClick={onClose} disabled={busy}>
          {t("certs.cancel")}
        </button>
        <button
          type="button"
          className={styles.primaryButton}
          onClick={submit}
          disabled={busy || cert.trim() === "" || key.trim() === ""}
        >
          {busy ? t("certs.busy") : t("certs.renewButton")}
        </button>
      </div>
    </Modal>
  );
}

export function Certificates() {
  const { t, lang } = useI18n();
  const [certs, setCerts] = useState<CertListItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [renewTarget, setRenewTarget] = useState<CertListItem | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<CertListItem | null>(null);
  // Revocation at the CA failed: next confirm deletes without it.
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  // Die JustDNS-CA: eine je Instanz, hier ist ihr Ort. Erneuern nur auf der
  // Hauptnode, eine zweite frische Wurzel würde den Sync gewinnen.
  const { isAdmin, isPrimary } = useAuth();
  const [localCa, setLocalCa] = useState<LocalCaView | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .localCa()
      .then((view) => !cancelled && setLocalCa(view))
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    api
      .certs()
      .then((list) => !cancelled && setCerts(list))
      .catch(() => {
        if (!cancelled) {
          setCerts([]);
          setError(t("certs.loadError"));
        }
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function downloadCa(cert: CertListItem, format: "crt" | "pem") {
    try {
      const blob = await api.downloadCertCa(cert.id);
      const name = `${cert.name || cert.id}-ca.${format}`;
      // .crt ist dieselbe Wurzel als DER, das Format, das Windows und Android
      // beim Doppelklick erwarten. Umgewandelt wird im Browser, damit es keinen
      // zweiten Endpunkt braucht.
      saveBlob(format === "pem" ? blob : derOf(await blob.text()), name);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : t("certs.saveError"));
    }
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    setDeleteBusy(true);
    setError(null);
    try {
      const list = await api.deleteCert(deleteTarget.id, revokeError !== null);
      setCerts(list);
      setDeleteTarget(null);
      setRevokeError(null);
    } catch (e) {
      if (e instanceof ApiError && e.status === 502) setRevokeError((apiErrorText(e) ?? e.message).replace(/^revocation failed: /, ""));
      else setError(e instanceof ApiError ? e.message : t("certs.saveError"));
    } finally {
      setDeleteBusy(false);
    }
  }

  // An empty list after a successful load would be unusual (the store keeps a
  // default), so treat it as the store being unavailable.
  const storeUnavailable = certs !== null && certs.length === 0 && !error;
  const soonCutoff = Date.now() + SOON_DAYS * 24 * 60 * 60 * 1000;

  return (
    <WriteGuard>
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>{t("certs.title")}</h1>
          <p className={styles.lead}>{t("certs.intro")}</p>
        </div>
      </header>

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {localCa?.available ? (
        <LocalCaPanel ca={localCa} canWrite={isAdmin && isPrimary} onChanged={setLocalCa} />
      ) : null}

      {certs === null ? (
        <div className={`${styles.card} ${styles.skeleton}`} aria-busy="true">
          <span className={styles.srOnly}>{t("common.loading")}</span>
          <i />
          <i />
        </div>
      ) : storeUnavailable ? (
        <p className={styles.banner}>{t("certs.unavailable")}</p>
      ) : (
        <>
          {certs.length === 0 ? (
            <div className={`${styles.card} ${styles.empty}`}>
              <svg className={styles.emptyArt} viewBox="0 0 120 60" aria-hidden="true">
                <rect x="38" y="8" width="44" height="34" rx="6" />
                <path d="M48 20h24M48 28h16" />
                <circle cx="74" cy="44" r="8" />
                <path d="M70 51l-2 8 6-3 6 3-2-8" />
              </svg>
              <h2 className={styles.emptyTitle}>{t("certs.empty")}</h2>
              <p className={styles.emptyText}>{t("certs.emptyHint")}</p>
            </div>
          ) : (
            <ul className={`${styles.card} ${styles.certList}`}>
              {certs.map((cert) => {
                const soon = !cert.expired && cert.notAfterMs <= soonCutoff;
                return (
                  <li key={cert.id} className={styles.certRow} data-state={cert.expired ? "expired" : soon ? "soon" : undefined}>
                    <span className={styles.glyph} aria-hidden="true">
                      <svg viewBox="0 0 24 24">
                        <rect x="5" y="10.5" width="14" height="10" rx="2.5" />
                        <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
                      </svg>
                    </span>
                    <div className={styles.certMain}>
                      <span className={styles.certName}>
                        {cert.name}
                        <span className={styles.kind}>
                          {t(KIND_LABEL[cert.kind] ?? "certs.kindUploaded")}
                        </span>
                      </span>
                      <span className={styles.certSub}>
                        <span className={styles.subject} title={`${t("certs.colSubject")}: ${cert.subject}`}>
                          {cert.subject || "…"}
                        </span>
                        <span className={styles.fingerprint} title={`${t("certs.colFingerprint")}: ${cert.fingerprint}`}>
                          {cert.fingerprint}
                        </span>
                        {cert.issuerFingerprint ? (
                          <span
                            className={styles.fingerprint}
                            title={`${t("certs.issuer")}: ${cert.issuerFingerprint}`}
                          >
                            {t("certs.issuerShort", { fingerprint: cert.issuerFingerprint })}
                          </span>
                        ) : null}
                      </span>
                    </div>
                    <div className={styles.expiry}>
                      <span className={styles.cellLabel}>{t("certs.colExpiry")}</span>
                      <span className={styles.expiryDate}>{formatExpiry(cert.notAfterMs, lang)}</span>
                      {cert.expired ? (
                        <span className={styles.badgeExpired}>{t("certs.badgeExpired")}</span>
                      ) : soon ? (
                        <span className={styles.badgeSoon}>{t("certs.badgeSoon")}</span>
                      ) : null}
                    </div>
                    <div className={styles.used}>
                      <span className={styles.cellLabel}>{t("certs.colUsedBy")}</span>
                      {cert.usedBy.length === 0 ? (
                        <span className={styles.usedNone}>{t("certs.usedByNone")}</span>
                      ) : (
                        <span className={styles.usedTags}>
                          {cert.usedBy.map((id) => (
                            <span key={id} className={styles.usedTag}>
                              {USED_BY_LABEL[id] ? t(USED_BY_LABEL[id]) : id}
                            </span>
                          ))}
                        </span>
                      )}
                    </div>
                    <div className={styles.rowActions}>
                      {cert.hasCa ? (
                        <>
                          <button
                            type="button"
                            className={styles.rowButton}
                            onClick={() => void downloadCa(cert, "crt")}
                          >
                            {t("certs.downloadCaCrt")}
                          </button>
                          <button
                            type="button"
                            className={styles.rowButton}
                            onClick={() => void downloadCa(cert, "pem")}
                          >
                            {t("certs.downloadCaPem")}
                          </button>
                        </>
                      ) : null}
                      <button
                        type="button"
                        className={styles.rowButton}
                        onClick={() => setRenewTarget(cert)}
                      >
                        {t("certs.renew")}
                      </button>
                      <button
                        type="button"
                        className={styles.rowButtonDanger}
                        onClick={() => setDeleteTarget(cert)}
                        disabled={cert.usedBy.length > 0}
                      >
                        {t("certs.delete")}
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}

          <AddCertificate onSaved={setCerts} />
          <WebHttpsCard certs={certs} onError={setError} />
        </>
      )}

      {renewTarget ? (
        <RenewModal
          target={renewTarget}
          onClose={() => setRenewTarget(null)}
          onSaved={setCerts}
        />
      ) : null}

      {deleteTarget ? (
        <ConfirmDialog
          title={t("certs.deleteConfirmTitle")}
          body={t(deleteTarget.kind === "acme" ? "certs.deleteConfirmBodyAcme" : "certs.deleteConfirmBody", {
            name: deleteTarget.name,
          })}
          details={revokeError ? <p role="alert">{t("acme.revokeFailed", { error: revokeError })}</p> : undefined}
          confirmLabel={revokeError ? t("acme.removeUnrevoked") : t("certs.deleteConfirmAction")}
          cancelLabel={t("certs.cancel")}
          busy={deleteBusy}
          onConfirm={confirmDelete}
          onCancel={() => {
            setDeleteTarget(null);
            setRevokeError(null);
          }}
        />
      ) : null}
    </div>
    </WriteGuard>
  );
}
