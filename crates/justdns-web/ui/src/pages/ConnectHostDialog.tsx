// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useMemo, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { Modal } from "../components/Modal";
import { Seg } from "../components/Seg";
import {
  api,
  apiErrorText,
  type ConnectHost,
  type ConnectReach,
  type ConnectSuggestion,
  type ConnectView,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./JustConnect.module.css";

type Place = "folder" | "private";
type Login = "stored" | "ask";

/** New or existing SSH host. Free address + port, no device list needed. */
export function ConnectHostDialog({
  view,
  host,
  prefill,
  onClose,
  onSaved,
}: {
  view: ConnectView;
  /** Absent: new host. */
  host?: ConnectHost;
  /** Pre-filled values for a new host (duplicate). */
  prefill?: ConnectHost;
  onClose: () => void;
  onSaved: (id: string, connect: boolean) => void;
}) {
  const { t } = useI18n();
  const folders = useMemo(
    () =>
      view.folders
        .filter((f) => f.rights.manage || f.id === host?.folder)
        .sort((a, b) => a.name.localeCompare(b.name)),
    [view.folders, host?.folder],
  );
  const canFolder = folders.length > 0;
  const canPrivate = view.me.canOwnPrivate;

  const src = host ?? prefill;
  const [address, setAddress] = useState(src?.address ?? "");
  const [name, setName] = useState(src && src.name !== src.address ? src.name : "");
  // New host: empty until the user gives a port (SSH may sit elsewhere).
  const [port, setPort] = useState(src ? String(src.port) : "");
  const [username, setUsername] = useState(src?.username ?? "root");
  const [place, setPlace] = useState<Place>(
    src ? (src.private ? "private" : "folder") : canFolder ? "folder" : "private",
  );
  const [folder, setFolder] = useState(src?.folder ?? folders[0]?.id ?? "");
  // Nothing stored yet: asking is the only way that works.
  const [login, setLogin] = useState<Login>(
    src ? (src.credential ? "stored" : "ask") : view.credentials.length > 0 ? "stored" : "ask",
  );
  const [credential, setCredential] = useState(src?.credential?.id ?? "");
  const [credential, setCredential] = useState(host?.credential?.id ?? "");
  const [agentForwarding, setAgentForwarding] = useState(host?.agentForwarding ?? false);
  const [recordSession, setRecordSession] = useState(host?.recordSession ?? false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [hostKey, setHostKey] = useState(host?.hostKey ?? null);
  const [tagsText, setTagsText] = useState((host?.tags ?? []).join(", "));

  // Shared credentials: admins attach them, others keep the one already set.
  const credentials = view.credentials.filter(
    (c) =>
      c.private === (place === "private") &&
      (place === "private" || view.me.isAdmin || c.id === host?.credential?.id),
  );
  const chosenCredential = credentials.some((c) => c.id === credential)
    ? credential
    : (credentials[0]?.id ?? "");
  const portGiven = port.trim() !== "";
  const portNumber = portGiven ? Number(port) : 22;
  const portValid = Number.isInteger(portNumber) && portNumber >= 1 && portNumber <= 65535;

  const [suggestions, setSuggestions] = useState<ConnectSuggestion[]>([]);
  const [suggestOpen, setSuggestOpen] = useState(false);
  const [reach, setReach] = useState<{ port: number; state: ConnectReach | "checking" } | null>(null);

  useEffect(() => {
    if (host) return;
    api
      .connectSuggestions()
      .then((r) => setSuggestions(r.suggestions))
      .catch(() => setSuggestions([]));
  }, [host]);

  // Check only a port the user gave, and only a target that changed.
  const target = address.trim();
  const changed = !host || target !== host.address || portNumber !== host.port;
  useEffect(() => {
    setReach(null);
    if (!portGiven || !portValid || !target || !changed) return;
    let stale = false;
    const timer = window.setTimeout(() => {
      setReach({ port: portNumber, state: "checking" });
      api
        .probeConnectTarget(target, portNumber)
        .then((r) => {
          if (!stale) setReach({ port: portNumber, state: r.state });
        })
        .catch(() => {
          if (!stale) setReach(null);
        });
    }, 700);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target, port]);

  const needle = target.toLowerCase();
  const matches = suggestions
    .filter((s) => !needle || s.name.toLowerCase().includes(needle) || s.address.toLowerCase().includes(needle))
    .slice(0, 6);
  const exact = suggestions.some((s) => s.address === target);

  function pick(s: ConnectSuggestion) {
    setAddress(s.address);
    if (!name.trim()) setName(s.name);
    setSuggestOpen(false);
  }
  const valid =
    address.trim() !== "" &&
    username.trim() !== "" &&
    portValid &&
    (place === "private" || folder !== "") &&
    (login === "ask" || chosenCredential !== "");

  if (!host && !canFolder && !canPrivate) {
    return (
      <Modal open onClose={onClose} title={t("connect.host.newTitle")}>
        <p>{t("connect.host.needFolder")}</p>
        <div className={styles.dialogActions}>
          <button type="button" className={styles.ghostButton} onClick={onClose}>
            {t("connect.cancel")}
          </button>
        </div>
      </Modal>
    );
  }

  async function save(connect: boolean) {
    if (!valid || busy) return;
    setBusy(true);
    setError(null);
    const body = {
      name: name.trim() || address.trim(),
      address: address.trim(),
      port: portNumber,
      username: username.trim(),
      folder: place === "folder" ? folder : null,
      private: place === "private",
      credential: login === "stored" ? chosenCredential : null,
      tags: tagsText.split(",").map((s) => s.trim()).filter(Boolean),
      agentForwarding,
      recordSession,
    };
    try {
      if (host) {
        await api.updateConnectHost(host.id, body);
        onSaved(host.id, connect);
      } else {
        const { id } = await api.createConnectHost(body);
        onSaved(id, connect);
      }
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
      setBusy(false);
    }
  }

  async function remove() {
    if (!host) return;
    setBusy(true);
    try {
      await api.deleteConnectHost(host.id);
      onSaved(host.id, false);
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
      setBusy(false);
      setConfirmDelete(false);
    }
  }

  async function forgetKey() {
    if (!host) return;
    try {
      await api.forgetConnectHostKey(host.id);
      setHostKey(null);
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
    }
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    void save(!host);
  }

  return (
    <Modal
      open
      onClose={confirmDelete ? () => undefined : onClose}
      title={host ? t("connect.host.editTitle") : t("connect.host.newTitle")}
      variant="wide"
    >
      <form className={styles.hostForm} onSubmit={onSubmit}>
        <div
          className={`${styles.field} ${styles.full} ${styles.suggestWrap}`}
          onBlur={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setSuggestOpen(false);
          }}
        >
          <label className={styles.label} htmlFor="jc-address">
            {t("connect.host.address")}
          </label>
          <input
            id="jc-address"
            className={styles.input}
            value={address}
            onChange={(e) => {
              setAddress(e.target.value);
              setSuggestOpen(true);
            }}
            onFocus={() => setSuggestOpen(true)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && suggestOpen) {
                e.stopPropagation();
                setSuggestOpen(false);
              }
            }}
            placeholder={t("connect.host.addressHint")}
            autoComplete="off"
            spellCheck={false}
            aria-expanded={suggestOpen}
            aria-controls="jc-suggest"
            autoFocus
          />
          {!host && suggestOpen && (matches.length > 0 || (target && !exact)) ? (
            <div className={styles.suggest} id="jc-suggest">
              {target && !exact ? (
                <button
                  type="button"
                  className={styles.suggestItem}
                  data-direct
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => setSuggestOpen(false)}
                >
                  <b>{t("connect.suggest.direct", { address: target })}</b>
                  <small>{t("connect.suggest.directHint")}</small>
                </button>
              ) : null}
              {matches.map((s) => (
                <button
                  key={`${s.source}-${s.name}-${s.address}`}
                  type="button"
                  className={styles.suggestItem}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => pick(s)}
                >
                  <b>{s.name}</b>
                  <span className={styles.suggestAddr}>{s.address}</span>
                  <small>
                    {s.source === "device" ? t("connect.suggest.device") : t("connect.suggest.justport")}
                  </small>
                </button>
              ))}
            </div>
          ) : null}
        </div>
        <label className={styles.field}>
          <span className={styles.label}>{t("connect.host.name")}</span>
          <input
            className={styles.input}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={address.trim() || undefined}
            autoComplete="off"
          />
        </label>
        <label className={styles.field}>
          <span className={styles.label}>{t("connect.host.port")}</span>
          <input
            className={styles.input}
            value={port}
            onChange={(e) => setPort(e.target.value.replace(/[^0-9]/g, ""))}
            inputMode="numeric"
            placeholder="22"
            aria-invalid={!portValid}
          />
        </label>
        <label className={styles.field}>
          <span className={styles.label}>{t("connect.host.user")}</span>
          <input
            className={styles.input}
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            autoComplete="off"
            spellCheck={false}
          />
        </label>

        {reach || !portGiven ? (
        <p
          className={`${styles.full} ${
            reach?.state === "open"
              ? styles.okText
              : reach && reach.state !== "checking"
                ? styles.warnText
                : styles.hint
          }`}
          role="status"
        >
          {reach
            ? t(`connect.reach.${reach.state}` as "connect.reach.open", { port: reach.port })
            : !portGiven
              ? t("connect.host.portHint")
              : null}
        </p>
        ) : null}

        {!host && canFolder && canPrivate ? (
          <div className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>{t("connect.host.place")}</span>
            <Seg<Place>
              ariaLabel={t("connect.host.place")}
              value={place}
              onChange={setPlace}
              options={[
                { value: "folder", label: t("connect.host.folder") },
                { value: "private", label: t("connect.private") },
              ]}
            />
          </div>
        ) : null}

        {place === "folder" ? (
          <>
            <label className={styles.field}>
              <span className={styles.label}>{t("connect.host.folder")}</span>
              <select className={styles.input} value={folder} onChange={(e) => setFolder(e.target.value)}>
                {folders.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </select>
            </label>
            <p className={`${styles.hint} ${styles.fieldHint}`}>{t("connect.host.inheritHint")}</p>
          </>
        ) : (
          <p className={`${styles.hint} ${styles.full}`}>{t("connect.host.privateHint")}</p>
        )}

        <div className={`${styles.field} ${styles.full}`}>
          <span className={styles.label}>{t("connect.host.login")}</span>
          <Seg<Login>
            ariaLabel={t("connect.host.login")}
            value={login}
            onChange={setLogin}
            options={[
              { value: "stored", label: t("connect.host.loginStored") },
              { value: "ask", label: t("connect.host.loginAsk") },
            ]}
          />
        </div>

        {login === "stored" ? (
          credentials.length > 0 ? (
            <label className={`${styles.field} ${styles.full}`}>
              <span className={styles.label}>{t("connect.host.credential")}</span>
              <select
                className={styles.input}
                value={chosenCredential}
                onChange={(e) => setCredential(e.target.value)}
              >
                {credentials.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <p className={`${styles.hint} ${styles.full}`}>{t("connect.host.noCredential")}</p>
          )
        ) : null}

        <label className={`${styles.field} ${styles.full}`}>
          <span className={styles.label}>Tags</span>
          <input
            className={styles.input}
            value={tagsText}
            onChange={(e) => setTagsText(e.target.value)}
            placeholder="web, production, monitoring"
            autoComplete="off"
          />
        <label className={`${styles.checkRow} ${styles.full}`}>
          <input
            type="checkbox"
            checked={agentForwarding}
            onChange={(e) => setAgentForwarding(e.target.checked)}
          />
          {t("connect.host.agentForwarding")}
        </label>

        <label className={`${styles.checkRow} ${styles.full}`}>
          <input
            type="checkbox"
            checked={recordSession}
            onChange={(e) => setRecordSession(e.target.checked)}
          />
          {t("connect.host.recordSession")}
        </label>

        {host ? (
          <div className={`${styles.keyRow} ${styles.full}`}>
            <span className={styles.label}>{t("connect.host.keyLabel")}</span>
            <code className={styles.keyValue}>{hostKey ?? t("connect.host.keyNone")}</code>
            {hostKey ? (
              <button type="button" className={styles.ghostButtonSm} onClick={() => void forgetKey()}>
                {t("connect.host.forgetKey")}
              </button>
            ) : null}
          </div>
        ) : null}

        {error ? (
          <p className={`${styles.errorText} ${styles.full}`} role="alert">
            {error}
          </p>
        ) : null}

        <div className={`${styles.dialogActions} ${styles.full}`}>
          {host ? (
            <button
              type="button"
              className={`${styles.dangerButton} ${styles.pushLeft}`}
              onClick={() => setConfirmDelete(true)}
              disabled={busy}
            >
              {t("connect.host.delete")}
            </button>
          ) : null}
          <button type="button" className={styles.ghostButton} onClick={onClose}>
            {t("connect.cancel")}
          </button>
          {host ? (
            <button type="submit" className={styles.primaryButton} disabled={!valid || busy}>
              {t("connect.host.save")}
            </button>
          ) : (
            <>
              <button
                type="button"
                className={styles.ghostButton}
                disabled={!valid || busy}
                onClick={() => void save(false)}
              >
                {t("connect.host.save")}
              </button>
              <button type="submit" className={styles.primaryButton} disabled={!valid || busy}>
                {t("connect.host.saveConnect")}
              </button>
            </>
          )}
        </div>
      </form>

      {confirmDelete && host
        ? createPortal(
            <ConfirmDialog
              title={t("connect.host.deleteTitle")}
              body={t("connect.host.deleteBody", { name: host.name })}
              confirmLabel={t("connect.host.delete")}
              cancelLabel={t("connect.cancel")}
              busy={busy}
              onConfirm={() => void remove()}
              onCancel={() => setConfirmDelete(false)}
            />,
            document.body,
          )
        : null}
    </Modal>
  );
}
