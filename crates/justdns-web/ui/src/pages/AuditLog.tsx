// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useMemo, useState } from "react";

import { api, type AuditEntry, type AuditQuery } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Account.module.css";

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
  "backup.export",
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
  "ha.node.config",
  "ha.node.update",
  "ha.cluster.update",
  "support.bundle",
  "diag.page_capture.start",
  "diag.page_capture.stop",
  "support.reproduce",
  "support.reproduce.stop",
  "certs.create",
  "certs.generate",
  "certs.upload",
  "certs.renew",
  "certs.delete",
  "update.start",
  "home.login.throttled",
  "port.login",
  "cache.clear",
  "justgeo.reload",
  "blocking.pause",
  "blocking.resume",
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

const PAGE_SIZE = 50;

export function AuditLog() {
  const { t, lang } = useI18n();
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [offset, setOffset] = useState(0);
  const [filterActor, setFilterActor] = useState("");
  const [filterAction, setFilterAction] = useState("");
  const [filterOutcome, setFilterOutcome] = useState("");
  const [expanded, setExpanded] = useState<number | null>(null);

  const query = useMemo<AuditQuery>(
    () => ({
      limit: PAGE_SIZE,
      offset,
      actor: filterActor || undefined,
      action: filterAction || undefined,
      outcome: filterOutcome || undefined,
    }),
    [offset, filterActor, filterAction, filterOutcome],
  );

  const refresh = useCallback(() => {
    setLoading(true);
    api
      .audit(query)
      .then(setEntries)
      .catch(() => {})
      .finally(() => setLoading(false));
  }, [query]);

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

  function resetFilters() {
    setFilterActor("");
    setFilterAction("");
    setFilterOutcome("");
    setOffset(0);
  }

  const hasFilters = filterActor || filterAction || filterOutcome;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>{t("audit.title")}</h1>
          <p className={styles.lead}>{t("audit.lede")}</p>
        </div>
        <div className={styles.headActions}>
          <a
            href={api.auditCsv()}
            download="audit-log.csv"
            className={styles.button}
            style={{ textDecoration: "none" }}
          >
            {t("audit.exportCsv")}
          </a>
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

      {/* Filter bar */}
      <section className={styles.card} style={{ padding: "0.75rem 1rem", display: "flex", gap: "0.75rem", flexWrap: "wrap", alignItems: "center" }}>
        <input
          type="text"
          placeholder={t("audit.filterActor")}
          value={filterActor}
          onChange={(e) => { setFilterActor(e.target.value); setOffset(0); }}
          className={styles.input}
          style={{ maxWidth: "12rem" }}
        />
        <input
          type="text"
          placeholder={t("audit.filterAction")}
          value={filterAction}
          onChange={(e) => { setFilterAction(e.target.value); setOffset(0); }}
          className={styles.input}
          style={{ maxWidth: "12rem" }}
        />
        <select
          value={filterOutcome}
          onChange={(e) => { setFilterOutcome(e.target.value); setOffset(0); }}
          className={styles.input}
          style={{ maxWidth: "10rem" }}
        >
          <option value="">{t("audit.allOutcomes")}</option>
          <option value="success">{t("audit.success")}</option>
          <option value="failure">{t("audit.failure")}</option>
        </select>
        {hasFilters && (
          <button type="button" className={styles.link} onClick={resetFilters}>
            {t("audit.clearFilters")}
          </button>
        )}
      </section>

      <section className={`${styles.card} ${styles.auditTable}`} aria-busy={loading}>
        {entries.length === 0 ? (
          loading ? (
            <div className={styles.skeleton} aria-hidden="true">
              <i /><i /><i /><i />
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
                const isExpanded = expanded === i;
                return (
                  <li
                    key={`${e.time}-${i}`}
                    className={styles.auditRow}
                    data-outcome={ok ? "ok" : "fail"}
                    onClick={() => setExpanded(isExpanded ? null : i)}
                    style={{ cursor: "pointer" }}
                  >
                    <span className={styles.auditTime}>{formatTime(e.time)}</span>
                    <span className={styles.auditActor}>{e.actor}</span>
                    <span className={styles.auditAction}>
                      {actionLabel(e.action)}
                      {e.detail && <span className={styles.auditDetail}>{e.detail}</span>}
                    </span>
                    <span className={styles.auditTarget}>{e.target ?? "\u2026"}</span>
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
                    {isExpanded && (e.ip || e.userAgent || e.nodeId || e.detail) && (
                      <div className={styles.auditExpand} onClick={(ev) => ev.stopPropagation()}>
                        {e.ip && <div><strong>IP:</strong> {e.ip}</div>}
                        {e.userAgent && <div><strong>User-Agent:</strong> {e.userAgent}</div>}
                        {e.nodeId && <div><strong>Node:</strong> {e.nodeId}</div>}
                        {e.detail && <div><strong>{t("audit.detail")}:</strong> {e.detail}</div>}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </section>

      {/* Pagination */}
      {(entries.length === PAGE_SIZE || offset > 0) && (
        <div style={{ display: "flex", gap: "0.5rem", justifyContent: "center", padding: "0.5rem 0" }}>
          <button
            type="button"
            className={styles.button}
            disabled={offset === 0}
            onClick={() => setOffset(Math.max(0, offset - PAGE_SIZE))}
          >
            {t("audit.prev")}
          </button>
          <button
            type="button"
            className={styles.button}
            disabled={entries.length < PAGE_SIZE}
            onClick={() => setOffset(offset + PAGE_SIZE)}
          >
            {t("audit.next")}
          </button>
        </div>
      )}
    </div>
  );
}
