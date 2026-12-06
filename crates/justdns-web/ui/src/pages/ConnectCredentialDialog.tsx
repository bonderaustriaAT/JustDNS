// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useState, type FormEvent } from "react";

import { Modal } from "../components/Modal";
import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import { api, apiErrorText, type ConnectCredential, type ConnectSecretInput } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./JustConnect.module.css";

export type CredentialDialogMode =
  | { kind: "new" }
  | { kind: "replace"; credential: ConnectCredential }
  | { kind: "rename"; credential: ConnectCredential };

type SecretMode = "generateKey" | "importKey" | "password";

/** New credential, new secret for an existing one, or a new name. */
export function ConnectCredentialDialog({
  mode,
  isAdmin,
  onClose,
  onSaved,
}: {
  mode: CredentialDialogMode;
  isAdmin: boolean;
  onClose: () => void;
  onSaved: () => Promise<void>;
}) {
  const { t } = useI18n();
  const existing = mode.kind === "new" ? null : mode.credential;
  const [name, setName] = useState(existing?.name ?? "");
  const [secretMode, setSecretMode] = useState<SecretMode>(
    existing?.kind === "password" ? "password" : "generateKey",
  );
  const [privateKey, setPrivateKey] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [password, setPassword] = useState("");
  // Editors only own private credentials.
  const [isPrivate, setIsPrivate] = useState(!isAdmin);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<string | null>(null);

  const needsSecret = mode.kind !== "rename";
  const secretReady =
    secretMode === "generateKey" ||
    (secretMode === "importKey" && privateKey.trim() !== "") ||
    (secretMode === "password" && password !== "");
  const valid = (mode.kind === "replace" || name.trim() !== "") && (!needsSecret || secretReady);

  function secret(): ConnectSecretInput {
    if (secretMode === "importKey") {
      return { mode: "importKey", privateKey, passphrase: passphrase || undefined };
    }
    if (secretMode === "password") return { mode: "password", password };
    return { mode: "generateKey" };
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!valid || busy) return;
    setBusy(true);
    setError(null);
    try {
      let publicKey: string | null = null;
      if (mode.kind === "new") {
        ({ publicKey } = await api.createConnectCredential({
          name: name.trim(),
          private: isPrivate,
          secret: secret(),
        }));
      } else if (mode.kind === "replace") {
        ({ publicKey } = await api.updateConnectCredential(mode.credential.id, { secret: secret() }));
      } else {
        await api.updateConnectCredential(mode.credential.id, { name: name.trim() });
      }
      // Forget the secret in the form at once.
      setPrivateKey("");
      setPassphrase("");
      setPassword("");
      await onSaved();
      if (secretMode === "generateKey" && needsSecret && publicKey) {
        setCreated(publicKey);
        setBusy(false);
      } else {
        onClose();
      }
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
      setBusy(false);
    }
  }

  if (created) {
    return (
      <Modal open onClose={onClose} title={t("connect.cred.createdTitle")} variant="wide">
        <p className={styles.hint}>{t("connect.cred.createdHint")}</p>
        <code className={`${styles.pubKey} ${styles.pubKeyBig}`}>{created}</code>
        <div className={styles.dialogActions}>
          <button
            type="button"
            className={styles.ghostButton}
            onClick={() => void navigator.clipboard?.writeText(created)}
          >
            {t("connect.cred.copyKey")}
          </button>
          <button type="button" className={styles.primaryButton} onClick={onClose} autoFocus>
            {t("connect.cred.done")}
          </button>
        </div>
      </Modal>
    );
  }

  const title =
    mode.kind === "new"
      ? t("connect.cred.newTitle")
      : mode.kind === "replace"
        ? t("connect.cred.replaceTitle", { name: mode.credential.name })
        : t("connect.cred.renameTitle");

  return (
    <Modal open onClose={onClose} title={title} variant="wide">
      <form className={styles.folderForm} onSubmit={submit} autoComplete="off">
        {mode.kind !== "replace" ? (
          <label className={styles.field}>
            <span className={styles.label}>{t("connect.cred.name")}</span>
            <input
              className={styles.input}
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="homelab-ed25519"
              autoFocus
            />
          </label>
        ) : null}

        {needsSecret ? (
          <div className={styles.field}>
            <span className={styles.label}>{t("connect.cred.mode")}</span>
            <Seg<SecretMode>
              ariaLabel={t("connect.cred.mode")}
              value={secretMode}
              onChange={(mode) => {
                setSecretMode(mode);
                setPrivateKey("");
                setPassphrase("");
                setPassword("");
              }}
              options={[
                { value: "generateKey", label: t("connect.cred.modeGenerate") },
                { value: "importKey", label: t("connect.cred.modeImport") },
                { value: "password", label: t("connect.cred.modePassword") },
              ]}
            />
          </div>
        ) : null}

        {needsSecret && secretMode === "generateKey" ? (
          <p className={styles.hint}>{t("connect.cred.generateHint")}</p>
        ) : null}

        {needsSecret && secretMode === "importKey" ? (
          <>
            <label className={styles.field}>
              <span className={styles.label}>{t("connect.cred.privateKey")}</span>
              <textarea
                className={`${styles.input} ${styles.textarea}`}
                value={privateKey}
                onChange={(e) => setPrivateKey(e.target.value)}
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
                spellCheck={false}
                rows={6}
              />
            </label>
            <label className={styles.field}>
              <span className={styles.label}>{t("connect.cred.passphrase")}</span>
              <input
                className={styles.input}
                type="password"
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
                autoComplete="off"
              />
            </label>
          </>
        ) : null}

        {needsSecret && secretMode === "password" ? (
          <label className={styles.field}>
            <span className={styles.label}>{t("connect.cred.password")}</span>
            <input
              className={styles.input}
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="new-password"
            />
          </label>
        ) : null}

        {mode.kind === "new" && isAdmin ? (
          <div className={styles.overrideRow}>
            <span>
              <span className={styles.optLabel}>{t("connect.cred.privateToggle")}</span>
              <span className={styles.hint}>{t("connect.cred.privateToggleHint")}</span>
            </span>
            <Toggle label={t("connect.cred.privateToggle")} checked={isPrivate} onChange={setIsPrivate} />
          </div>
        ) : null}

        {error ? (
          <p className={styles.errorText} role="alert">
            {error}
          </p>
        ) : null}

        <div className={styles.dialogActions}>
          <button type="button" className={styles.ghostButton} onClick={onClose}>
            {t("connect.cancel")}
          </button>
          <button type="submit" className={styles.primaryButton} disabled={!valid || busy}>
            {t("connect.cred.save")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
