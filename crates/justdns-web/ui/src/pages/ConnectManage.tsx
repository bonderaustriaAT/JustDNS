// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useMemo, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { NavLink } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import {
  api,
  apiErrorText,
  DEFAULT_MODULES,
  type ConnectCredential,
  type ConnectGrant,
  type ConnectView,
  type UserInfo,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useSettings } from "../state/settings";
import { ConnectCredentialDialog, type CredentialDialogMode } from "./ConnectCredentialDialog";
import styles from "./JustConnect.module.css";

type Panel = "rights" | "credentials" | "security";

/** Dialogs leave the glass box: its backdrop-filter would trap `position: fixed`. */
function Overlay({ children }: { children: ReactNode }) {
  return createPortal(children, document.body);
}

/** Rights (admins), credentials (owners, admins), the TOTP switch (admins). */
export function ConnectManage({ view, onChanged }: { view: ConnectView; onChanged: () => Promise<void> }) {
  const { t } = useI18n();
  const admin = view.me.isAdmin;
  const [panel, setPanel] = useState<Panel>(admin ? "rights" : "credentials");

  const options = admin
    ? [
        { value: "rights" as const, label: t("connect.manage.tabRights") },
        { value: "credentials" as const, label: t("connect.manage.tabCredentials") },
        { value: "security" as const, label: t("connect.manage.tabSecurity") },
      ]
    : [{ value: "credentials" as const, label: t("connect.manage.tabCredentials") }];

  return (
    <div className={styles.manage}>
      {options.length > 1 ? (
        <Seg<Panel> ariaLabel={t("connect.manage.open")} value={panel} onChange={setPanel} options={options} />
      ) : null}
      {panel === "rights" && admin ? <RightsPanel view={view} onChanged={onChanged} /> : null}
      {panel === "credentials" ? <CredentialsPanel view={view} onChanged={onChanged} /> : null}
      {panel === "security" && admin ? <SecurityPanel view={view} /> : null}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Rights
// ---------------------------------------------------------------------------

type Scope = { kind: "folder"; id: string } | { kind: "host"; id: string };
type Field = "connect" | "useCredential" | "manage";

function normalise(g: ConnectGrant): ConnectGrant {
  const manage = !!g.manage;
  const useCredential = manage || !!g.useCredential;
  const connect = useCredential || !!g.connect;
  return { user: g.user, connect, useCredential, manage };
}

/** Flip one right; on implies the weaker ones, off clears the stronger ones. */
function flip(g: ConnectGrant, field: Field): ConnectGrant {
  const n = normalise(g);
  const on = !n[field];
  if (field === "manage") return { ...n, manage: on, useCredential: on || n.useCredential, connect: on || n.connect };
  if (field === "useCredential") {
    return { ...n, useCredential: on, connect: on || n.connect, manage: on ? n.manage : false };
  }
  return { user: n.user, connect: on, useCredential: on ? n.useCredential : false, manage: on ? n.manage : false };
}

function RightsPanel({ view, onChanged }: { view: ConnectView; onChanged: () => Promise<void> }) {
  const { t } = useI18n();
  const [users, setUsers] = useState<UserInfo[] | null>(null);
  const [scope, setScope] = useState<Scope | null>(null);
  const [draft, setDraft] = useState<ConnectGrant[]>([]);
  const [override, setOverride] = useState(false);
  const [folderName, setFolderName] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    api
      .users()
      .then(setUsers)
      .catch((e: unknown) => setMessage({ ok: false, text: apiErrorText(e) ?? String(e) }));
  }, []);

  const folders = useMemo(
    () => [...view.folders].sort((a, b) => a.name.localeCompare(b.name)),
    [view.folders],
  );

  // Default scope: the first folder.
  const current = scope ?? (folders[0] ? { kind: "folder" as const, id: folders[0].id } : null);
  const folder = current?.kind === "folder" ? folders.find((f) => f.id === current.id) : undefined;
  const host = current?.kind === "host" ? view.hosts.find((h) => h.id === current.id) : undefined;
  const parent = host ? folders.find((f) => f.id === host.folder) : undefined;

  // Load the scope's grants into the draft.
  const scopeKey = current ? `${current.kind}:${current.id}` : "";
  useEffect(() => {
    setMessage(null);
  }, [scopeKey]);
  // Saved state of the scope only, so a reload for something else keeps edits.
  const savedKey = JSON.stringify(
    folder ? [folder.name, folder.grants ?? []] : host ? [host.grants ?? null, parent?.grants ?? []] : null,
  );
  useEffect(() => {
    if (folder) {
      setDraft((folder.grants ?? []).map(normalise));
      setFolderName(folder.name);
      setOverride(false);
    } else if (host) {
      const own = host.grants ?? null;
      setOverride(own !== null);
      setDraft((own ?? parent?.grants ?? []).map(normalise));
    }
    // Reset only when the scope or its saved data change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scopeKey, savedKey]);

  if (folders.length === 0) {
    return <p className={styles.treeNote}>{t("connect.rights.noFolders")}</p>;
  }

  const editable = !!folder || override;
  const grantOf = (user: string) => draft.find((g) => g.user === user) ?? { user };

  function toggle(user: string, field: Field) {
    const next = flip(grantOf(user), field);
    setDraft((list) => [...list.filter((g) => g.user !== user), next]);
  }

  async function save() {
    setBusy(true);
    setMessage(null);
    const grants = draft.map(normalise).filter((g) => g.connect);
    try {
      if (folder) {
        await api.updateConnectFolder(folder.id, { name: folderName.trim() || folder.name, grants });
      } else if (host) {
        await api.updateConnectHost(host.id, {
          name: host.name,
          address: host.address,
          port: host.port,
          username: host.username,
          folder: host.folder,
          credential: host.credential?.id ?? null,
          grants: override ? grants : null,
        });
      }
      await onChanged();
      setMessage({ ok: true, text: t("connect.rights.saved") });
    } catch (e) {
      setMessage({ ok: false, text: apiErrorText(e) ?? String(e) });
    } finally {
      setBusy(false);
    }
  }

  async function removeFolder() {
    if (!folder) return;
    setBusy(true);
    try {
      await api.deleteConnectFolder(folder.id);
      setScope(null);
      setConfirmDelete(false);
      await onChanged();
    } catch (e) {
      setConfirmDelete(false);
      setMessage({ ok: false, text: apiErrorText(e) ?? String(e) });
    } finally {
      setBusy(false);
    }
  }

  const roleKey = (role: UserInfo["role"]) => `connect.rights.role.${role}` as MessageKey;

  return (
    <div className={styles.rights}>
      <nav className={styles.scopeList} aria-label={t("connect.rights.scope")}>
        <h2 className={styles.groupTitle}>{t("connect.rights.scope")}</h2>
        {folders.map((f) => {
          const hosts = view.hosts
            .filter((h) => h.folder === f.id)
            .sort((a, b) => a.name.localeCompare(b.name));
          return (
            <div key={f.id} className={styles.group}>
              <button
                type="button"
                className={styles.scopeItem}
                aria-current={current?.kind === "folder" && current.id === f.id ? "true" : undefined}
                onClick={() => setScope({ kind: "folder", id: f.id })}
              >
                <span className={styles.nodeName}>
                  {f.name}
                  <small>{t("connect.rights.hosts", { count: hosts.length })}</small>
                </span>
              </button>
              {hosts.map((h) => (
                <button
                  key={h.id}
                  type="button"
                  className={`${styles.scopeItem} ${styles.scopeHost}`}
                  aria-current={current?.kind === "host" && current.id === h.id ? "true" : undefined}
                  onClick={() => setScope({ kind: "host", id: h.id })}
                >
                  <span className={styles.nodeName}>{h.name}</span>
                  {h.grants ? <span className={styles.badge}>{t("connect.rights.own")}</span> : null}
                </button>
              ))}
            </div>
          );
        })}
        <p className={styles.hint}>{t("connect.rights.scopeNote")}</p>
      </nav>

      <div className={styles.rightsMain}>
        <div className={styles.rightsHead}>
          <h2 className={styles.rightsTitle}>
            {folder
              ? t("connect.rights.folderTitle", { name: folder.name })
              : t("connect.rights.hostTitle", { name: host?.name ?? "" })}
          </h2>
          {folder ? (
            <div className={styles.rightsTools}>
              <input
                className={`${styles.input} ${styles.inputSm}`}
                value={folderName}
                onChange={(e) => setFolderName(e.target.value)}
                aria-label={t("connect.rights.folderName")}
              />
              <button type="button" className={styles.dangerButtonSm} onClick={() => setConfirmDelete(true)}>
                {t("connect.rights.deleteFolder")}
              </button>
            </div>
          ) : null}
        </div>

        {host ? (
          <div className={styles.overrideRow}>
            <span>
              <span className={styles.optLabel}>{t("connect.rights.override")}</span>
              <span className={styles.hint}>{t("connect.rights.overrideHint")}</span>
            </span>
            <Toggle label={t("connect.rights.override")} checked={override} onChange={setOverride} />
          </div>
        ) : null}

        <div className={styles.matrix} role="table" aria-label={t("connect.manage.tabRights")}>
          <div className={`${styles.mrow} ${styles.mhead}`} role="row">
            <span role="columnheader">{t("connect.rights.user")}</span>
            <span role="columnheader">{t("connect.rights.connect")}</span>
            <span role="columnheader">{t("connect.rights.useCredential")}</span>
            <span role="columnheader">{t("connect.rights.manage")}</span>
          </div>
          {(users ?? []).map((u) => {
            const g = normalise(grantOf(u.username));
            const fixed = u.role === "admin";
            const none = u.role === "portal";
            return (
              <div key={u.username} className={styles.mrow} role="row">
                <span className={styles.who} role="cell">
                  <span className={styles.avatar} aria-hidden="true">
                    {u.username.slice(0, 2).toUpperCase()}
                  </span>
                  <span>
                    {u.username}
                    <small>{t(roleKey(u.role))}</small>
                  </span>
                </span>
                {(["connect", "useCredential", "manage"] as const).map((field) => (
                  <span key={field} role="cell">
                    {fixed ? (
                      <span className={styles.lvl} data-on="fixed">
                        {t("connect.rights.always")}
                      </span>
                    ) : none ? (
                      <span className={styles.lvl}>{t("connect.rights.none")}</span>
                    ) : (
                      <button
                        type="button"
                        className={styles.lvl}
                        data-on={g[field] ? field : undefined}
                        aria-pressed={!!g[field]}
                        disabled={!editable}
                        onClick={() => toggle(u.username, field)}
                      >
                        {g[field] ? t("connect.rights.yes") : t("connect.rights.no")}
                      </button>
                    )}
                  </span>
                ))}
              </div>
            );
          })}
        </div>

        <dl className={styles.legend}>
          <div>
            <dt>{t("connect.rights.connect")}:</dt> <dd>{t("connect.rights.legendConnect")}</dd>
          </div>
          <div>
            <dt>{t("connect.rights.useCredential")}:</dt> <dd>{t("connect.rights.legendCredential")}</dd>
          </div>
          <div>
            <dt>{t("connect.rights.manage")}:</dt> <dd>{t("connect.rights.legendManage")}</dd>
          </div>
        </dl>

        <div className={styles.dialogActions}>
          {message ? (
            <span className={`${message.ok ? styles.okText : styles.errorText} ${styles.pushLeft}`} role="status">
              {message.text}
            </span>
          ) : null}
          <button type="button" className={styles.primaryButton} onClick={() => void save()} disabled={busy}>
            {t("connect.rights.save")}
          </button>
        </div>
      </div>

      {confirmDelete && folder ? (
        <Overlay>
          <ConfirmDialog
            title={t("connect.rights.deleteFolderTitle")}
            body={t("connect.rights.deleteFolderBody", { name: folder.name })}
            confirmLabel={t("connect.rights.deleteFolder")}
            cancelLabel={t("connect.cancel")}
            busy={busy}
            onConfirm={() => void removeFolder()}
            onCancel={() => setConfirmDelete(false)}
          />
        </Overlay>
      ) : null}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Credentials
// ---------------------------------------------------------------------------

function CredentialsPanel({ view, onChanged }: { view: ConnectView; onChanged: () => Promise<void> }) {
  const { t } = useI18n();
  const [dialog, setDialog] = useState<CredentialDialogMode | null>(null);
  const [toDelete, setToDelete] = useState<ConnectCredential | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const canAdd = view.me.isAdmin || view.me.canOwnPrivate;

  const list = useMemo(
    () =>
      [...view.credentials].sort(
        (a, b) => Number(a.private) - Number(b.private) || a.name.localeCompare(b.name),
      ),
    [view.credentials],
  );

  const mayEdit = (c: ConnectCredential) => c.private || view.me.isAdmin;

  async function copy(c: ConnectCredential) {
    if (!c.publicKey) return;
    try {
      await navigator.clipboard.writeText(c.publicKey);
      setCopied(c.id);
      window.setTimeout(() => setCopied((id) => (id === c.id ? null : id)), 2000);
    } catch {
      setError(c.publicKey);
    }
  }

  async function remove(c: ConnectCredential) {
    if (deleting) return;
    setDeleting(true);
    try {
      await api.deleteConnectCredential(c.id);
      setToDelete(null);
      await onChanged();
    } catch (e) {
      setToDelete(null);
      setError(apiErrorText(e) ?? String(e));
    } finally {
      setDeleting(false);
    }
  }

  return (
    <div className={styles.creds}>
      {canAdd ? (
        <div className={styles.credsHead}>
          <button type="button" className={styles.primaryButton} onClick={() => setDialog({ kind: "new" })}>
            <span aria-hidden="true">+</span>
            {t("connect.cred.add")}
          </button>
        </div>
      ) : null}

      {list.length === 0 ? <p className={styles.treeNote}>{t("connect.cred.empty")}</p> : null}

      {list.map((c) => (
        <div key={c.id} className={styles.cred}>
          <span className={styles.credIcon} aria-hidden="true">
            {c.kind === "key" ? (
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                <circle cx="8" cy="15" r="4" />
                <path d="M11 12l9-9M17 6l3 3M15 8l2 2" />
              </svg>
            ) : (
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                <rect x="4" y="10" width="16" height="10" rx="2" />
                <path d="M8 10V7a4 4 0 018 0v3" />
              </svg>
            )}
          </span>
          <span className={styles.credName}>
            {c.name}
            <small>
              {c.kind === "key" ? t("connect.cred.key") : t("connect.cred.password")} ·{" "}
              {c.private ? t("connect.cred.private") : t("connect.cred.shared")} ·{" "}
              {c.usedBy > 0 ? t("connect.cred.used", { count: c.usedBy }) : t("connect.cred.unused")}
            </small>
            {c.publicKey ? <code className={styles.pubKey}>{c.publicKey}</code> : null}
          </span>
          <span className={styles.credActions}>
            {c.publicKey ? (
              <button type="button" className={styles.ghostButtonSm} onClick={() => void copy(c)}>
                {copied === c.id ? t("connect.cred.copied") : t("connect.cred.copyKey")}
              </button>
            ) : null}
            {mayEdit(c) ? (
              <>
                <button
                  type="button"
                  className={styles.ghostButtonSm}
                  onClick={() => setDialog({ kind: "replace", credential: c })}
                >
                  {t("connect.cred.replace")}
                </button>
                <button
                  type="button"
                  className={styles.ghostButtonSm}
                  onClick={() => setDialog({ kind: "rename", credential: c })}
                >
                  {t("connect.cred.rename")}
                </button>
                <button type="button" className={styles.dangerButtonSm} onClick={() => setToDelete(c)}>
                  {t("connect.cred.delete")}
                </button>
              </>
            ) : null}
          </span>
        </div>
      ))}

      {error ? (
        <p className={styles.errorText} role="alert">
          {error}
        </p>
      ) : null}
      <p className={styles.hint}>{t("connect.cred.note")}</p>

      {dialog ? (
        <Overlay>
          <ConnectCredentialDialog
            mode={dialog}
            isAdmin={view.me.isAdmin}
            onClose={() => setDialog(null)}
            onSaved={onChanged}
          />
        </Overlay>
      ) : null}

      {toDelete ? (
        <Overlay>
          <ConfirmDialog
            title={t("connect.cred.deleteTitle")}
            body={t("connect.cred.deleteBody", { name: toDelete.name })}
            confirmLabel={t("connect.cred.delete")}
            cancelLabel={t("connect.cancel")}
            busy={deleting}
            onConfirm={() => void remove(toDelete)}
            onCancel={() => setToDelete(null)}
          />
        </Overlay>
      ) : null}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Security
// ---------------------------------------------------------------------------

function SecurityPanel({ view }: { view: ConnectView }) {
  const { t } = useI18n();
  const { settings, update } = useSettings();
  const modules = settings.modules ?? DEFAULT_MODULES;
  const current = modules.justConnect ?? { enabled: false };
  const on = current.requireTotp ?? false;

  return (
    <div className={styles.security}>
      <div className={styles.overrideRow}>
        <span>
          <span className={styles.optLabel}>{t("connect.security.title")}</span>
          <span className={styles.hint}>{t("connect.security.desc")}</span>
        </span>
        <Toggle
          label={t("connect.security.title")}
          checked={on}
          onChange={(v) => update("modules", { ...modules, justConnect: { ...current, requireTotp: v } })}
        />
      </div>
      {!view.me.mfa ? (
        <p className={styles.warnBox}>
          {t("connect.security.noMfa")}{" "}
          <NavLink to="/konto">{t("connect.security.noMfaLink")}</NavLink>
        </p>
      ) : null}
    </div>
  );
}
