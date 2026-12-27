// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef, useState, type FormEvent } from "react";

import { api, ApiError, type OidcProviderInfo, type Role, type UserInfo } from "../lib/api";
import { useJustHomeAvailable } from "../lib/home";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { OidcSettings } from "../components/OidcSettings";
import { WriteGuard } from "../components/WriteGuard";
import { useSettings } from "../state/settings";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { UserTokens } from "../components/ApiTokens";
import styles from "./Account.module.css";
import own from "./Users.module.css";

const ROLES: Role[] = ["admin", "editor", "viewer"];
const MIN_PASSWORD = 8;

function roleLabelKey(role: Role) {
  return role === "admin"
    ? "users.roleAdmin"
    : role === "editor"
      ? "users.roleEditor"
      : role === "portal"
        ? "users.rolePortal"
        : "users.roleViewer";
}

function roleHintKey(role: Role) {
  return role === "admin"
    ? "users.roleAdminHint"
    : role === "editor"
      ? "users.roleEditorHint"
      : role === "portal"
        ? "users.rolePortalHint"
        : "users.roleViewerHint";
}

/** User management (administrators only): create accounts, change roles, require
 *  two-factor, reset a password or a lost second factor, and delete accounts. New
 *  accounts are created through a dialog so the page stays a clean account list. */
export function Users() {
  const { t } = useI18n();
  const { username: me } = useAuth();
  const { settings, update } = useSettings();
  const globalMfa = settings.requireMfa;
  // "portal" only exists while JustHome does.
  const homeAvailable = useJustHomeAvailable() === true;
  const roles: Role[] = homeAvailable ? [...ROLES, "portal"] : ROLES;
  const [users, setUsers] = useState<UserInfo[]>([]);
  const [providers, setProviders] = useState<OidcProviderInfo[]>([]);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);

  // Add-user dialog.
  const [addOpen, setAddOpen] = useState(false);
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [role, setRole] = useState<Role>("viewer");
  const [requireMfa, setRequireMfa] = useState(false);
  const [adding, setAdding] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);

  // Password reset dialog; null = closed.
  const [pwFor, setPwFor] = useState<string | null>(null);
  const pwInput = useRef<HTMLInputElement>(null);
  const noticeRef = useRef<HTMLParagraphElement>(null);
  const focusNotice = useRef(false);
  const [nextPw, setNextPw] = useState("");
  const [showPw, setShowPw] = useState(false);
  const [pwBusy, setPwBusy] = useState(false);
  const [pwError, setPwError] = useState<string | null>(null);

  // Confirm step for MFA reset and delete.
  const [confirm, setConfirm] = useState<{ kind: "mfa" | "delete"; user: string } | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);
  const [tokensFor, setTokensFor] = useState<string | null>(null);

  // Runs after the Modal moved focus to its close button: start in the field.
  useEffect(() => {
    if (pwFor) pwInput.current?.focus();
  }, [pwFor]);

  // Deleted row is gone, focus the notice instead of a detached trigger.
  useEffect(() => {
    if (confirm || !focusNotice.current) return;
    focusNotice.current = false;
    noticeRef.current?.focus();
  }, [confirm]);

  async function refresh() {
    try {
      setUsers(await api.users());
    } catch {
      // Keep the last-known list on a transient failure.
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  // Provider names for the source badge; the id stands in when one is gone.
  useEffect(() => {
    api
      .oidcProviders()
      .then(setProviders)
      .catch(() => {});
  }, []);

  /** Label for an account's login source. */
  function sourceLabel(user: UserInfo) {
    const src = user.authSource;
    if (!src || src.type === "local") return t("users.sourceLocal");
    return providers.find((p) => p.id === src.provider)?.displayName ?? src.provider;
  }

  function report(error: unknown) {
    setMsg({ ok: false, text: error instanceof ApiError ? error.message : t("auth.loginFailed") });
  }

  function openAdd() {
    setAddError(null);
    setName("");
    setPassword("");
    setRole("viewer");
    setRequireMfa(false);
    setAddOpen(true);
  }

  async function onAdd(event: FormEvent) {
    event.preventDefault();
    setAddError(null);
    if (password.length < MIN_PASSWORD) {
      setAddError(t("auth.passwordTooShort", { min: MIN_PASSWORD }));
      return;
    }
    setAdding(true);
    try {
      await api.addUser(name.trim(), password, role, requireMfa);
      setAddOpen(false);
      setMsg({ ok: true, text: t("users.saved") });
      await refresh();
    } catch (cause) {
      setAddError(cause instanceof ApiError ? cause.message : t("auth.loginFailed"));
    } finally {
      setAdding(false);
    }
  }

  async function changeRole(user: string, nextRole: Role) {
    setMsg(null);
    try {
      await api.setUserRole(user, nextRole);
      setMsg({ ok: true, text: t("users.saved") });
      await refresh();
    } catch (cause) {
      report(cause);
      await refresh();
    }
  }

  async function toggleRequired(user: string, required: boolean) {
    setMsg(null);
    try {
      await api.setUserMfaRequired(user, required);
      setMsg({ ok: true, text: t("users.saved") });
      await refresh();
    } catch (cause) {
      report(cause);
      await refresh();
    }
  }

  function openPassword(user: string) {
    setNextPw("");
    setShowPw(false);
    setPwError(null);
    setPwFor(user);
  }

  async function onResetPassword(event: FormEvent) {
    event.preventDefault();
    if (!pwFor || pwBusy) return;
    setPwError(null);
    if (nextPw.length < MIN_PASSWORD) {
      setPwError(t("auth.passwordTooShort", { min: MIN_PASSWORD }));
      return;
    }
    setPwBusy(true);
    try {
      await api.resetUserPassword(pwFor, nextPw);
      setPwFor(null);
      setNextPw("");
      setMsg({ ok: true, text: t("users.passwordReset") });
    } catch (cause) {
      setPwError(cause instanceof ApiError ? cause.message : t("auth.loginFailed"));
      pwInput.current?.focus();
    } finally {
      setPwBusy(false);
    }
  }

  async function onConfirm() {
    if (!confirm) return;
    const { kind, user } = confirm;
    setMsg(null);
    setConfirmBusy(true);
    try {
      if (kind === "mfa") {
        await api.resetUserMfa(user);
        setMsg({ ok: true, text: t("users.mfaResetDone") });
      } else {
        await api.removeUser(user);
        setMsg({ ok: true, text: t("users.deleted") });
        focusNotice.current = true;
      }
      await refresh();
    } catch (cause) {
      report(cause);
    } finally {
      setConfirmBusy(false);
      setConfirm(null);
    }
  }

  return (
    <WriteGuard>
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>{t("users.title")}</h1>
          <p className={styles.lead}>{t("users.lede")}</p>
        </div>
        <div className={styles.headActions}>
          <button type="button" className={styles.buttonPrimary} onClick={openAdd}>
            {t("users.addButton")}
          </button>
        </div>
      </header>

      {/* Global two-factor requirement: OR counterpart to each account's flag. */}
      <section className={styles.mfaBanner} data-on={globalMfa || undefined}>
        <span className={styles.mfaShield} aria-hidden="true">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round">
            <path d="M12 3l7 3v5c0 4.2-2.8 7.4-7 9-4.2-1.6-7-4.8-7-9V6l7-3z" />
            <path d="M9 12l2 2 4-4" strokeLinecap="round" />
          </svg>
        </span>
        <div className={styles.mfaBannerText}>
          <span className={styles.mfaBannerTitle}>{t("users.globalMfa")}</span>
          <span className={styles.mfaBannerDesc}>
            {globalMfa ? t("users.globalMfaActive") : t("users.globalMfaDesc")}
          </span>
        </div>
        <Toggle
          checked={globalMfa}
          onChange={(on) => update("requireMfa", on)}
          label={t("users.globalMfa")}
        />
      </section>

      {msg && (
        <p ref={noticeRef} tabIndex={-1} className={msg.ok ? styles.noticeOk : styles.noticeErr} role="alert">
          {msg.text}
        </p>
      )}

      {/* The account list. */}
      <section className={`${styles.card} ${styles.userTable}`} aria-label={t("users.title")}>
        <div className={styles.userHead} aria-hidden="true">
          <span>{t("users.username")}</span>
          <span>{t("users.role")}</span>
          <span>{t("users.mfaColumn")}</span>
          <span>{t("users.pflichtColumn")}</span>
          <span />
        </div>
        <ul className={styles.userList}>
          {users.map((u) => (
            <li key={u.username} className={styles.userRow}>
              <div className={styles.who}>
                <span className={styles.avatar} aria-hidden="true">
                  {u.username.trim().charAt(0).toUpperCase() || "?"}
                </span>
                <span className={styles.whoName}>
                  <span className={styles.whoLine}>
                    <strong title={u.username}>{u.username}</strong>
                    {u.username === me && <span className={styles.you}>{t("users.you")}</span>}
                  </span>
                  <span
                    className={
                      u.authSource && u.authSource.type === "oidc"
                        ? styles.sourceOidc
                        : styles.sourceLocal
                    }
                  >
                    {sourceLabel(u)}
                  </span>
                </span>
              </div>
              <div className={styles.userRole}>
                <select
                  className={styles.select}
                  value={u.role}
                  onChange={(e) => changeRole(u.username, e.target.value as Role)}
                  aria-label={`${t("users.role")}: ${u.username}`}
                >
                  {(roles.includes(u.role) ? roles : [...roles, u.role]).map((r) => (
                    <option key={r} value={r}>
                      {t(roleLabelKey(r))}
                    </option>
                  ))}
                </select>
              </div>
              <div className={styles.userMfa}>
                <span className={styles.cellLabel}>{t("users.mfaColumn")}</span>
                <span className={u.mfaEnabled ? styles.badgeOn : styles.badge}>
                  {u.mfaEnabled && <span className={styles.badgeDot} aria-hidden="true" />}
                  {u.mfaEnabled ? t("users.mfaOn") : t("users.mfaOff")}
                </span>
              </div>
              <div className={styles.userReq}>
                <span className={styles.cellLabel}>{t("users.pflichtColumn")}</span>
                {globalMfa ? (
                  <span className={styles.enforcedBadge} title={t("users.enforcedGlobally")}>
                    {t("users.enforced")}
                  </span>
                ) : (
                  <Toggle
                    checked={u.mfaRequired}
                    onChange={(on) => toggleRequired(u.username, on)}
                    label={`${t("users.requireMfa")}: ${u.username}`}
                  />
                )}
              </div>
              <div className={styles.rowActions}>
                <button
                  type="button"
                  className={styles.buttonSm}
                  onClick={() => openPassword(u.username)}
                >
                  {t("users.resetPassword")}
                </button>
                {(u.tokens ?? 0) > 0 && (
                  <button
                    type="button"
                    className={styles.buttonSm}
                    onClick={() => setTokensFor(u.username)}
                  >
                    {u.tokens === 1 ? t("users.tokensOne") : t("users.tokens", { count: u.tokens ?? 0 })}
                  </button>
                )}
                {u.mfaEnabled && (
                  <button
                    type="button"
                    className={styles.buttonSm}
                    onClick={() => setConfirm({ kind: "mfa", user: u.username })}
                  >
                    {t("users.resetMfa")}
                  </button>
                )}
                {/* Wrapper: a disabled button shows no tooltip of its own. */}
                <span title={u.username === me ? t("users.deleteSelfHint") : undefined}>
                  <button
                    type="button"
                    className={styles.buttonDangerSm}
                    onClick={() => setConfirm({ kind: "delete", user: u.username })}
                    disabled={u.username === me}
                  >
                    {t("users.delete")}
                  </button>
                </span>
              </div>
            </li>
          ))}
        </ul>
      </section>

      <OidcSettings />

      {/* Create a user. */}
      <Modal open={addOpen} onClose={() => setAddOpen(false)} title={t("users.addDialog")}>
        <form className={styles.form} onSubmit={onAdd}>
          {addError && (
            <p className={styles.noticeErr} role="alert">
              {addError}
            </p>
          )}
          <label className={styles.field}>
            <span className={styles.label}>{t("users.username")}</span>
            <input
              className={styles.input}
              type="text"
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
              required
            />
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("users.password")}</span>
            <input
              className={styles.input}
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
            <span className={styles.hint}>{t("auth.minChars", { min: MIN_PASSWORD })}</span>
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("users.role")}</span>
            <select
              className={styles.select}
              value={role}
              onChange={(e) => setRole(e.target.value as Role)}
            >
              {roles.map((r) => (
                <option key={r} value={r}>
                  {t(roleLabelKey(r))}
                </option>
              ))}
            </select>
            <span className={styles.hint}>{t(roleHintKey(role))}</span>
          </label>
          <label className={styles.toggleField}>
            <span>{t("users.requireMfa")}</span>
            <input
              type="checkbox"
              role="switch"
              className={styles.toggleInput}
              checked={requireMfa}
              onChange={(e) => setRequireMfa(e.target.checked)}
            />
            <span className={styles.toggleTrack} aria-hidden="true">
              <span className={styles.toggleKnob} />
            </span>
          </label>
          <div className={styles.dialogActions}>
            <button type="button" className={styles.button} onClick={() => setAddOpen(false)}>
              {t("account.cancel")}
            </button>
            <button className={styles.buttonPrimary} type="submit" disabled={adding}>
              {adding ? t("users.creating") : t("users.create")}
            </button>
          </div>
        </form>
      </Modal>

      {/* Set a new password for someone else. */}
      <Modal
        open={pwFor !== null}
        onClose={() => {
          if (!pwBusy) setPwFor(null);
        }}
        title={t("users.newPasswordFor", { name: pwFor ?? "" })}
      >
        <form className={styles.form} onSubmit={onResetPassword} noValidate>
          {pwError && (
            <p className={styles.noticeErr} role="alert" id="users-new-pw-err">
              {pwError}
            </p>
          )}
          <div className={styles.field}>
            <label className={styles.label} htmlFor="users-new-pw">
              {t("users.password")}
            </label>
            <span className={own.pwWrap}>
              <input
                ref={pwInput}
                id="users-new-pw"
                aria-describedby={pwError ? "users-new-pw-hint users-new-pw-err" : "users-new-pw-hint"}
                className={styles.input}
                type={showPw ? "text" : "password"}
                autoComplete="new-password"
                value={nextPw}
                minLength={MIN_PASSWORD}
                onChange={(e) => setNextPw(e.target.value)}
                aria-invalid={pwError ? true : undefined}
                required
              />
              <button
                type="button"
                className={own.reveal}
                aria-pressed={showPw}
                aria-label={showPw ? t("users.hidePassword") : t("users.showPassword")}
                title={showPw ? t("users.hidePassword") : t("users.showPassword")}
                onClick={() => setShowPw((v) => !v)}
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z" />
                  <circle cx="12" cy="12" r="3" />
                  {showPw && <path d="M4 4l16 16" />}
                </svg>
              </button>
            </span>
            <span className={styles.hint} id="users-new-pw-hint">
              {t("auth.minChars", { min: MIN_PASSWORD })}
            </span>
          </div>
          <div className={styles.dialogActions}>
            <button type="button" className={styles.button} onClick={() => setPwFor(null)} disabled={pwBusy}>
              {t("account.cancel")}
            </button>
            <button className={styles.buttonPrimary} type="submit" aria-disabled={pwBusy || undefined} aria-busy={pwBusy || undefined}>
              {t("users.setPassword")}
            </button>
          </div>
        </form>
      </Modal>

      <Modal
        open={tokensFor !== null}
        onClose={() => setTokensFor(null)}
        title={t("users.tokensTitle", { name: tokensFor ?? "" })}
      >
        {tokensFor && <UserTokens username={tokensFor} onChanged={() => void refresh()} />}
      </Modal>

      {confirm && (
        <ConfirmDialog
          title={
            confirm.kind === "mfa"
              ? t("users.confirmResetMfaTitle", { name: confirm.user })
              : t("users.confirmDelete", { name: confirm.user })
          }
          body={confirm.kind === "mfa" ? t("users.confirmResetMfaBody") : t("users.confirmDeleteBody")}
          confirmLabel={confirm.kind === "mfa" ? t("users.resetMfa") : t("users.delete")}
          cancelLabel={t("account.cancel")}
          busy={confirmBusy}
          onConfirm={() => void onConfirm()}
          onCancel={() => setConfirm(null)}
        />
      )}
    </div>
    </WriteGuard>
  );
}
