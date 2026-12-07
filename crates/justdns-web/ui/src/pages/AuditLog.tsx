// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useState } from "react";

import { api, type AuditEntry } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Account.module.css";

/** The actions we have a translated label for; any other is shown verbatim. */
const KNOWN_ACTIONS = new Set([
  "login.success",
  "login.failure",
  "login.throttled",
  "logout",
  "setup.admin",
  "account.password",
  "mfa.enable",
  "mfa.disable",
  "mfa.recovery",
  "user.create",
  "user.delete",
  "user.role",
  "user.password",
  "user.mfaRequired",
  "user.mfaReset",
  "token.create",
  "token.revoke",
  "token.auth_failed",
  "settings.update",
  "settings.sync",
  "backup.restore",
  "ha.enable",
  "ha.disable",
  "ha.connect",
  "ha.disconnect",
  "ha.leave",
  "ha.peer.joined",
  "ha.key",
  "ha.key.reveal",
  "ha.address",
  "ha.primary",
  "ha.test",
  "ha.drill.start",
  "ha.drill.stop",
  "ha.drain.start",
  "ha.drain.stop",
  "ha.diagnostics",
  "support.bundle",
  "ha.node.config",
  "ha.node.update",
  "ha.cluster.update",
  "diag.page_capture.start",
  "diag.page_capture.stop",
  "support.reproduce",
  "support.reproduce.stop",
  "backup.export",
  "certs.create",
  "certs.generate",
  "certs.upload",
  "certs.renew",
  "certs.delete",
  "update.start",
  "home.login.throttled",
  "port.login",
  "lists.allow.add",
  "lists.allow.remove",
  "lists.allow.note",
  "lists.block.add",
  "lists.block.remove",
  "lists.block.note",
  "lists.subscription.add",
  "lists.subscription.update",
  "lists.subscription.remove",
  "lists.preset.update",
  "lists.refresh",
  "rewrites.add",
  "rewrites.update",
  "rewrites.remove",
  "rewrites.enabled",
  "aliases.add",
  "aliases.update",
  "aliases.remove",
  "clients.add",
  "clients.update",
  "clients.remove",
  "clients.allow",
  "groups.add",
  "groups.update",
  "groups.remove",
  "schedules.add",
  "schedules.update",
  "schedules.remove",
  "justport.create",
  "justport.update",
  "justport.delete",
  "justport.ca",
  "connect.folder.create",
  "connect.folder.update",
  "connect.folder.delete",
  "connect.host.create",
  "connect.host.update",
  "connect.host.delete",
  "connect.hostkey.trust",
  "connect.hostkey.forget",
  "connect.credential.create",
  "connect.credential.replace",
  "connect.credential.rename",
  "connect.credential.delete",
  "connect.session.open",
  "connect.unlock",
  "connect.session.close",
]);

/** The security audit trail (administrators only): recent sign-ins and account
 *  and settings changes, newest first. */
export function AuditLog() {
  const { t, lang } = useI18n();
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(() => {
    setLoading(true);
    api
      .audit(300)
      .then(setEntries)
      .catch(() => {
        /* keep the last-known entries */
      })
      .finally(() => setLoading(false));
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  function actionLabel(action: string): string {
    return KNOWN_ACTIONS.has(action) ? t(`audit.a.${action}` as MessageKey) : action;
  }

  function formatTime(iso: string): string {
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? iso : date.toLocaleString(lang);
  }

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>{t("audit.title")}</h1>
          <p className={styles.lead}>{t("audit.lede")}</p>
        </div>
        <div className={styles.headActions}>
          <button
            type="button"
            className={styles.button}
            onClick={refresh}
            disabled={loading}
            data-busy={loading || undefined}
          >
            {t("audit.refresh")}
          </button>
        </div>
      </header>

      <section className={`${styles.card} ${styles.auditTable}`} aria-busy={loading}>
        {entries.length === 0 ? (
          loading ? (
            <div className={styles.skeleton} aria-hidden="true">
              <i />
              <i />
              <i />
              <i />
            </div>
          ) : (
            <div className={styles.empty}>
              <svg className={styles.emptyArt} viewBox="0 0 120 60" aria-hidden="true">
                <path d="M60 8l22 9v14c0 12-9 19-22 23-13-4-22-11-22-23V17z" />
                <path d="M51 31l6 6 12-12" />
                <path d="M4 54h30M86 54h30" />
              </svg>
              <h2 className={styles.emptyTitle}>{t("audit.empty")}</h2>
              <p className={styles.emptyText}>{t("audit.emptyHint")}</p>
            </div>
          )
        ) : (
          <>
            <div className={styles.auditHead} aria-hidden="true">
              <span>{t("audit.time")}</span>
              <span>{t("audit.actor")}</span>
              <span>{t("audit.action")}</span>
              <span>{t("audit.target")}</span>
              <span>{t("audit.outcome")}</span>
            </div>
            <ul className={styles.auditList}>
              {entries.map((e, i) => {
                const ok = e.outcome === "success";
                return (
                  <li key={`${e.time}-${i}`} className={styles.auditRow} data-outcome={ok ? "ok" : "fail"}>
                    <span className={styles.auditTime}>{formatTime(e.time)}</span>
                    <span className={styles.auditActor}>{e.actor}</span>
                    <span className={styles.auditAction}>
                      {actionLabel(e.action)}
                      {e.detail && <span className={styles.auditDetail}>{e.detail}</span>}
                    </span>
                    <span className={styles.auditTarget}>{e.target ?? "…"}</span>
                    <span className={styles.auditOutcome}>
                      <span className={styles.mk} data-ok={ok || undefined}>
                        <i aria-hidden="true">
                          <svg viewBox="0 0 24 24">
                            {ok ? <path d="M5 12.5l4.5 4.5L19 7.5" /> : <path d="M7 7l10 10M17 7L7 17" />}
                          </svg>
                        </i>
                        {ok ? t("audit.success") : t("audit.failure")}
                      </span>
                    </span>
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </section>
    </div>
  );
}
