import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { NavLink } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import { api, apiErrorText, type ForwardRule, type Group } from "../lib/api";
import { markTutorialDone, namesClients, protocolLabel, tutorialDone } from "../lib/forwarding";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import { ForwardRuleEditor, type DeviceOption } from "./ForwardRuleEditor";
import { ForwardTestDialog } from "./ForwardTestDialog";
import { ForwardTutorial } from "./ForwardTutorial";
import styles from "./ConditionalForwarding.module.css";

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

type Editing = { mode: "new" } | { mode: "edit"; rule: ForwardRule } | null;

export function ConditionalForwarding() {
  const { t } = useI18n();
  const { canEdit } = useAuth();
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.conditionalForwarding?.enabled ?? false;

  const [rules, setRules] = useState<ForwardRule[] | null>(null);
  const [devices, setDevices] = useState<DeviceOption[]>([]);
  const [groups, setGroups] = useState<Group[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());

  const [editing, setEditing] = useState<Editing>(null);
  const [testing, setTesting] = useState<ForwardRule | null>(null);
  const [confirming, setConfirming] = useState<ForwardRule | null>(null);
  // Tutorial: "visit" on first page visit, "create" before the first rule's editor.
  const [tutorial, setTutorial] = useState<"visit" | "create" | "manual" | null>(() =>
    tutorialDone() ? null : "visit",
  );

  const load = useCallback(
    (signal?: AbortSignal) =>
      api
        .forwarding(signal)
        .then((view) => {
          setRules(view.rules);
          setError(null);
        })
        .catch(() => {
          if (signal?.aborted) return;
          setError(t("cf.loadFailed"));
        }),
    [t],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    api
      .clients(controller.signal)
      .then((view) => {
        setDevices(
          view.clients
            .filter((row) => row.known && row.name)
            .map((row) => ({ target: row.target, name: row.name! })),
        );
        setGroups(view.groups);
      })
      .catch(() => {
        // Picker just offers "Alle".
      });
    return () => controller.abort();
  }, [load]);

  const deviceNames = useMemo(
    () => new Map(devices.map((device) => [device.target, device.name])),
    [devices],
  );
  const groupNames = useMemo(() => new Map(groups.map((group) => [group.id, group.name])), [groups]);

  function closeTutorial(finished: boolean, dontShow: boolean) {
    const from = tutorial;
    if (finished || dontShow) markTutorialDone();
    setTutorial(null);
    if (from === "create") setEditing({ mode: "new" });
  }

  function startNew() {
    if (rules && rules.length === 0 && !tutorialDone()) setTutorial("create");
    else setEditing({ mode: "new" });
  }

  async function mutate(key: string, action: () => Promise<unknown>) {
    setPending((prev) => new Set(prev).add(key));
    setError(null);
    try {
      await action();
      await load();
      return true;
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
      return false;
    } finally {
      setPending((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
    }
  }

  function appliesTo(rule: ForwardRule): string {
    const names = [
      ...rule.groups.map((id) => groupNames.get(id) ?? id),
      ...rule.devices.map((target) => deviceNames.get(target) ?? target),
    ];
    if (names.length === 0) return t("cf.appliesAll");
    if (names.length <= 2) return names.join(", ");
    return `${names.slice(0, 2).join(", ")} +${names.length - 2}`;
  }

  const activeCount = rules?.filter((rule) => rule.enabled).length ?? 0;

  const header = (
    <header className={styles.header}>
      <div className={styles.headText}>
        <h1 className={styles.title}>
          {t("nav.forwarding")}
          <InfoHint label={t("nav.forwarding")} text={t("cf.hint")} />
        </h1>
        <p className={styles.lead}>
          {rules && rules.length > 0
            ? rich(t(rules.length === 1 ? "cf.sentenceOne" : "cf.sentence", { n: "§0§", on: "§1§" }), [rules.length, activeCount])
            : t("cf.lead")}
        </p>
      </div>
      <div className={styles.headerActions}>
        <button type="button" className={styles.ghostButton} onClick={() => setTutorial("manual")}>
          {t("cf.tut.open")}
        </button>
        {moduleOn ? (
          <WriteGuard>
            <button type="button" className={styles.primaryButton} onClick={startNew}>
              <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
                <path d="M12 5v14M5 12h14" />
              </svg>
              {/* Plus kommt aus dem Icon */}
              {t("cf.newRule").replace(/^\+\s*/, "")}
            </button>
          </WriteGuard>
        ) : null}
      </div>
    </header>
  );

  return (
    <div className={styles.page}>
      {header}

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("cf.moduleOff")}</p>
          <NavLink to="/module" className={styles.noticeLink}>
            {t("cf.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {rules === null ? (
        !error ? <p className={styles.muted}>{t("common.loading")}</p> : null
      ) : rules.length === 0 ? (
        <div className={styles.empty}>
          <svg className={styles.art} viewBox="0 0 120 60" aria-hidden="true">
            <circle cx="16" cy="30" r="7" />
            <path d="M23 30h26M49 30l18-14h26M49 30l18 14h26" />
            <rect x="93" y="9" width="18" height="14" rx="3" />
            <rect x="93" y="37" width="18" height="14" rx="3" />
          </svg>
          <p className={styles.emptyTitle}>{t("cf.emptyTitle")}</p>
          <p className={styles.muted}>{t("cf.emptyBody")}</p>
          {moduleOn ? (
            <WriteGuard>
              <button type="button" className={styles.primaryButton} onClick={startNew}>
                {t("cf.newRule")}
              </button>
            </WriteGuard>
          ) : null}
        </div>
      ) : (
        <div className={styles.tableWrap}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th className={styles.switchHead}>
                  <span className={styles.srOnly}>{t("cf.col.status")}</span>
                </th>
                <th>{t("cf.col.zone")}</th>
                <th>{t("cf.col.target")}</th>
                <th>{t("cf.col.appliesTo")}</th>
                <th>{t("cf.col.options")}</th>
                <th className={styles.actionsHead}>
                  <span className={styles.srOnly}>{t("cf.col.actions")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rules.map((rule) => {
                const first = rule.targets[0];
                const busy =
                  pending.has(`en:${rule.id}`) || pending.has(`rm:${rule.id}`);
                const scope = rule.kind === "domain" ? rule.zone : rule.network;
                const subtitle =
                  rule.kind === "network"
                    ? rule.name
                      ? `${t("cf.reverse")} · ${rule.name}`
                      : t("cf.reverse")
                    : rule.name;
                return (
                  <tr key={rule.id} data-off={!rule.enabled || undefined}>
                    <td className={styles.switchCell}>
                      <WriteGuard>
                        <Toggle
                          label={
                            rule.enabled
                              ? t("cf.disable", { zone: scope })
                              : t("cf.enable", { zone: scope })
                          }
                          checked={rule.enabled}
                          disabled={busy}
                          onChange={(enabled) =>
                            void mutate(`en:${rule.id}`, () =>
                              api.updateForwardRule({ ...rule, enabled }),
                            )
                          }
                        />
                      </WriteGuard>
                    </td>
                    <td data-label={t("cf.col.zone")}>
                      <div className={styles.zoneCell}>
                        <span className={styles.zone}>{scope}</span>
                        {subtitle ? <span className={styles.subtitle}>{subtitle}</span> : null}
                      </div>
                    </td>
                    <td data-label={t("cf.col.target")}>
                      {first ? (
                        <div className={styles.targetCell}>
                          <span className={styles.mono}>{first.address}</span>
                          {first.protocol !== "plain" ? (
                            <span className={styles.tag} data-tone="info">
                              {protocolLabel(first.protocol)}
                            </span>
                          ) : null}
                          {rule.targets.length > 1 ? (
                            <span
                              className={styles.tag}
                              title={rule.targets
                                .slice(1)
                                .map((target) => target.address)
                                .join(", ")}
                            >
                              +{rule.targets.length - 1}
                            </span>
                          ) : null}
                        </div>
                      ) : null}
                    </td>
                    <td className={styles.applies} data-label={t("cf.col.appliesTo")}>
                      {appliesTo(rule)}
                    </td>
                    <td data-label={t("cf.col.options")}>
                      <div className={styles.tagLine}>
                        {rule.filter ? (
                          <span className={styles.tag} data-tone="ok">
                            {t("cf.opt.filtered")}
                          </span>
                        ) : (
                          <span className={styles.tag} data-tone="warn">
                            {t("cf.opt.unfiltered")}
                          </span>
                        )}
                        {rule.dnssec ? <span className={styles.tag}>DNSSEC</span> : null}
                        {namesClients(rule) ? (
                          <span className={styles.tag} title={t("cf.opt.namesHint")}>
                            {t("cf.opt.names")}
                          </span>
                        ) : null}
                      </div>
                    </td>
                    <td className={styles.actionsCell}>
                      <div className={styles.rowActions}>
                        <button
                          type="button"
                          className={styles.smallButton}
                          onClick={() => setTesting(rule)}
                        >
                          {t("cf.test.action")}
                        </button>
                        <WriteGuard>
                          <div className={styles.rowActionsInner}>
                            <button
                              type="button"
                              className={styles.iconButton}
                              aria-label={t("cf.edit", { zone: scope })}
                              title={t("cf.edit", { zone: scope })}
                              disabled={busy}
                              onClick={() => setEditing({ mode: "edit", rule })}
                            >
                              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                                <path d="M4 20h4L19 9l-4-4L4 16v4z" />
                                <path d="M13.5 6.5l4 4" />
                              </svg>
                            </button>
                            <button
                              type="button"
                              className={styles.iconButton}
                              data-danger
                              aria-label={t("cf.remove", { zone: scope })}
                              title={t("cf.remove", { zone: scope })}
                              disabled={busy}
                              onClick={() => setConfirming(rule)}
                            >
                              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                                <path d="M4 7h16M10 11v6M14 11v6" />
                                <path d="M6 7l1 13h10l1-13M9 7V4h6v3" />
                              </svg>
                            </button>
                          </div>
                        </WriteGuard>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {tutorial && (tutorial !== "visit" || (loaded && moduleOn)) ? (
        <ForwardTutorial open onClose={closeTutorial} />
      ) : null}

      {editing && canEdit ? (
        <ForwardRuleEditor
          rule={editing.mode === "edit" ? editing.rule : undefined}
          rules={rules ?? []}
          devices={devices}
          groups={groups}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            void load();
          }}
        />
      ) : null}

      {testing ? <ForwardTestDialog rule={testing} onClose={() => setTesting(null)} /> : null}

      {confirming ? (
        <ConfirmDialog
          title={t("cf.removeTitle")}
          body={t("cf.removeBody", {
            zone: confirming.kind === "domain" ? confirming.zone : confirming.network,
          })}
          confirmLabel={t("cf.removeConfirm")}
          cancelLabel={t("cf.cancel")}
          busy={pending.has(`rm:${confirming.id}`)}
          onConfirm={() => {
            const target = confirming;
            void mutate(`rm:${target.id}`, () => api.deleteForwardRule(target.id)).then(() =>
              setConfirming(null),
            );
          }}
          onCancel={() => setConfirming(null)}
        />
      ) : null}
    </div>
  );
}
