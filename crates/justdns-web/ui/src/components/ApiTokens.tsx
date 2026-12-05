// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

// API tokens of the signed-in account: list, create (secret shown once), revoke.

import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  api,
  ApiError,
  notifyAccountChanged,
  type ApiTokenInfo,
  type CreatedApiToken,
  type Role,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "../pages/Account.module.css";

const RANK: Record<Role, number> = { portal: 0, viewer: 1, editor: 2, admin: 3 };
const TOKEN_ROLES: Role[] = ["viewer", "editor", "admin"];
/** Matches the server's per-account limit. */
const MAX_TOKENS = 20;

export function roleKey(role: Role) {
  return role === "admin"
    ? "users.roleAdmin"
    : role === "editor"
      ? "users.roleEditor"
      : role === "portal"
        ? "users.rolePortal"
        : "users.roleViewer";
}

export function formatWhen(ms: number | undefined, locale: string) {
  if (!ms) return "";
  return new Date(ms).toLocaleString(locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

/** Localised text for a failed token call; a follower's 403 gets its own hint. */
function useErrorText() {
  const { t } = useI18n();
  return (error: unknown) => {
    if (error instanceof ApiError && error.status === 403 && error.message.includes("read-only follower")) {
      return t("tokens.forbidden");
    }
    return error instanceof Error ? error.message : String(error);
  };
}

/** Load a list; a newer request wins over a slower older one. */
function useLatest() {
  const seq = useRef(0);
  return () => {
    const mine = ++seq.current;
    return () => mine === seq.current;
  };
}

export function ApiTokens({ userRole, mfaEnabled }: { userRole: Role; mfaEnabled: boolean }) {
  const { t, locale } = useI18n();
  const errorText = useErrorText();
  const latest = useLatest();
  const [tokens, setTokens] = useState<ApiTokenInfo[] | null>(null);
  const [name, setName] = useState("");
  const [role, setRole] = useState<Role>("viewer");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [created, setCreated] = useState<CreatedApiToken | null>(null);
  const [copied, setCopied] = useState<"yes" | "manual" | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const newRef = useRef<HTMLDivElement>(null);
  const secretRef = useRef<HTMLElement>(null);
  const msgRef = useRef<HTMLParagraphElement>(null);

  const roles = TOKEN_ROLES.filter((r) => RANK[r] <= RANK[userRole]);
  const atLimit = (tokens?.length ?? 0) >= MAX_TOKENS;

  async function load(signal?: AbortSignal) {
    const current = latest();
    try {
      const list = await api.accountTokens(signal);
      if (current()) setTokens(list);
      // No signal: reload after a change.
      if (!signal) notifyAccountChanged();
    } catch (error) {
      if (!signal?.aborted && current()) setMsg({ ok: false, text: errorText(error) });
    }
  }

  useEffect(() => {
    const ctrl = new AbortController();
    void load(ctrl.signal);
    return () => ctrl.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (created) newRef.current?.focus();
  }, [created]);

  async function onCreate(event: FormEvent) {
    event.preventDefault();
    setMsg(null);
    setBusy(true);
    try {
      const result = await api.createAccountToken(
        name.trim(),
        role,
        password,
        mfaEnabled ? code.trim() : undefined,
      );
      setCreated(result);
      setCopied(null);
      setName("");
      setPassword("");
      setCode("");
      await load();
    } catch (error) {
      setMsg({ ok: false, text: errorText(error) });
    } finally {
      setBusy(false);
    }
  }

  async function onRevoke(id: string) {
    setMsg(null);
    setBusy(true);
    try {
      await api.revokeAccountToken(id);
      setConfirmId(null);
      if (created?.id === id) setCreated(null);
      setMsg({ ok: true, text: t("tokens.revoked") });
      await load();
      msgRef.current?.focus();
    } catch (error) {
      setMsg({ ok: false, text: errorText(error) });
    } finally {
      setBusy(false);
    }
  }

  function selectSecret() {
    const node = secretRef.current;
    const selection = window.getSelection();
    if (!node || !selection) return;
    const range = document.createRange();
    range.selectNodeContents(node);
    selection.removeAllRanges();
    selection.addRange(range);
  }

  async function onCopy(secret: string) {
    try {
      // Undefined over plain HTTP: fall back to selecting the text.
      if (!navigator.clipboard) throw new Error("no clipboard");
      await navigator.clipboard.writeText(secret);
      setCopied("yes");
    } catch {
      selectSecret();
      setCopied("manual");
    }
  }

  return (
    <section className={`${styles.card} ${styles.cardPad}`}>
      <h2 className={styles.sectionTitle}>{t("tokens.title")}</h2>
      <p className={styles.hint}>{t("tokens.lede")}</p>

      {msg && (
        <p ref={msgRef} tabIndex={-1} className={msg.ok ? styles.noticeOk : styles.noticeErr} role="alert">
          {msg.text}
        </p>
      )}

      {created && (
        <div ref={newRef} tabIndex={-1} role="status" className={styles.tokenNew}>
          <span className={styles.stepTitle}>{t("tokens.createdTitle", { name: created.name })}</span>
          <span className={styles.hint}>{t("tokens.createdHint")}</span>
          <code ref={secretRef} className={styles.tokenSecret}>
            {created.token}
          </code>
          {copied === "manual" && <span className={styles.hint}>{t("tokens.copyManual")}</span>}
          <div className={styles.actions}>
            <button type="button" className={styles.buttonPrimary} onClick={() => void onCopy(created.token)}>
              <span aria-live="polite">{copied === "yes" ? t("tokens.copied") : t("tokens.copy")}</span>
            </button>
            <button type="button" className={styles.button} onClick={() => setCreated(null)}>
              {t("tokens.done")}
            </button>
          </div>
        </div>
      )}

      {tokens && tokens.length > 0 && (
        <ul className={styles.tokenList}>
          {tokens.map((token) => (
            <li key={token.id} className={styles.tokenRow}>
              <div className={styles.tokenMain}>
                <strong>{token.name}</strong>
                <span className={styles.tokenMeta}>
                  <code>{token.hint}…</code>
                  <span className={styles.badge}>{t(roleKey(token.role))}</span>
                </span>
                <span className={styles.tokenMeta}>
                  {t("tokens.createdAt", { when: formatWhen(token.createdMs, locale) })}
                  {" · "}
                  {token.lastUsedMs
                    ? t("tokens.lastUsed", { when: formatWhen(token.lastUsedMs, locale) })
                    : t("tokens.neverUsed")}
                </span>
              </div>
              <RevokeButtons
                name={token.name}
                busy={busy}
                confirming={confirmId === token.id}
                onAsk={() => setConfirmId(token.id)}
                onCancel={() => setConfirmId(null)}
                onConfirm={() => void onRevoke(token.id)}
              />
            </li>
          ))}
        </ul>
      )}
      {tokens && tokens.length === 0 && <p className={styles.hint}>{t("tokens.none")}</p>}

      <form className={styles.form} onSubmit={onCreate}>
        <div className={styles.row}>
          <label className={styles.field}>
            <span className={styles.label}>{t("tokens.name")}</span>
            <input
              className={styles.input}
              value={name}
              maxLength={64}
              placeholder={t("tokens.namePlaceholder")}
              onChange={(e) => setName(e.target.value)}
              required
            />
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("tokens.role")}</span>
            <select className={styles.select} value={role} onChange={(e) => setRole(e.target.value as Role)}>
              {roles.map((r) => (
                <option key={r} value={r}>
                  {t(roleKey(r))}
                </option>
              ))}
            </select>
          </label>
        </div>
        <span className={styles.hint}>{t("tokens.roleHint")}</span>
        <div className={styles.row}>
          <label className={styles.field}>
            <span className={styles.label}>{t("account.passwordToConfirm")}</span>
            <input
              className={styles.input}
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
          </label>
          {mfaEnabled && (
            <label className={styles.field}>
              <span className={styles.label}>{t("tokens.code")}</span>
              <input
                className={styles.input}
                inputMode="numeric"
                autoComplete="one-time-code"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                required
              />
            </label>
          )}
        </div>
        {atLimit && <span className={styles.hint}>{t("tokens.limit", { max: MAX_TOKENS })}</span>}
        <div className={styles.actions}>
          <button
            className={styles.buttonPrimary}
            type="submit"
            disabled={busy || atLimit || !name.trim() || !password}
          >
            {t("tokens.create")}
          </button>
        </div>
      </form>
    </section>
  );
}

/** Two-step revoke: ask, then confirm. */
function RevokeButtons({
  name,
  busy,
  confirming,
  onAsk,
  onCancel,
  onConfirm,
}: {
  name: string;
  busy: boolean;
  confirming: boolean;
  onAsk: () => void;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.rowActions}>
      {confirming ? (
        <>
          <button
            type="button"
            className={styles.buttonDangerSm}
            disabled={busy}
            autoFocus
            aria-label={`${t("tokens.revokeConfirm")}: ${name}`}
            onClick={onConfirm}
          >
            {t("tokens.revokeConfirm")}
          </button>
          <button type="button" className={styles.buttonSm} onClick={onCancel}>
            {t("account.cancel")}
          </button>
        </>
      ) : (
        <button
          type="button"
          className={styles.buttonSm}
          aria-label={`${t("tokens.revoke")}: ${name}`}
          onClick={onAsk}
        >
          {t("tokens.revoke")}
        </button>
      )}
    </div>
  );
}

/** Admin view of another account's tokens, with revoke. */
export function UserTokens({ username, onChanged }: { username: string; onChanged: () => void }) {
  const { t, locale } = useI18n();
  const errorText = useErrorText();
  const latest = useLatest();
  const [tokens, setTokens] = useState<ApiTokenInfo[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);

  async function load(signal?: AbortSignal) {
    const current = latest();
    try {
      const list = await api.userTokens(username, signal);
      if (current()) setTokens(list);
    } catch (e) {
      if (!signal?.aborted && current()) setError(errorText(e));
    }
  }

  useEffect(() => {
    const ctrl = new AbortController();
    void load(ctrl.signal);
    return () => ctrl.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [username]);

  async function revoke(id: string) {
    setBusy(true);
    setError(null);
    try {
      await api.revokeUserToken(username, id);
      setConfirmId(null);
      await load();
      onChanged();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={styles.form}>
      {error && (
        <p className={styles.noticeErr} role="alert">
          {error}
        </p>
      )}
      {tokens && tokens.length === 0 && <p className={styles.hint}>{t("users.tokensNone")}</p>}
      {tokens && tokens.length > 0 && (
        <ul className={styles.tokenList}>
          {tokens.map((token) => (
            <li key={token.id} className={styles.tokenRow}>
              <div className={styles.tokenMain}>
                <strong>{token.name}</strong>
                <span className={styles.tokenMeta}>
                  <code>{token.hint}…</code>
                  <span className={styles.badge}>{t(roleKey(token.role))}</span>
                  {t("tokens.createdAt", { when: formatWhen(token.createdMs, locale) })}
                </span>
              </div>
              <RevokeButtons
                name={token.name}
                busy={busy}
                confirming={confirmId === token.id}
                onAsk={() => setConfirmId(token.id)}
                onCancel={() => setConfirmId(null)}
                onConfirm={() => void revoke(token.id)}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
