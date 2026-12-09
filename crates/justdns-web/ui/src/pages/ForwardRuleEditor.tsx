import { useEffect, useMemo, useState, type FormEvent } from "react";

import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import {
  api,
  apiErrorText,
  type ForwardProtocol,
  type ForwardRule,
  type ForwardRuleDraft,
  type ForwardTarget,
  type ForwardTemplate,
  type Group,
} from "../lib/api";
import {
  MAX_TARGETS,
  blankRule,
  blankTarget,
  cleanRule,
  namesNetworkRule,
  protocolLabel,
  sameTargets,
  suggestedNamesNetwork,
  toDraft,
} from "../lib/forwarding";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { ForwardTestDialog } from "./ForwardTestDialog";
import styles from "./ConditionalForwarding.module.css";

export interface DeviceOption {
  target: string;
  name: string;
}

const PROTOCOLS: ForwardProtocol[] = ["plain", "dot", "doh"];

type FieldErrors = Partial<Record<"scope" | `target${number}` | `tls${number}`, MessageKey>>;

function validate(rule: ForwardRuleDraft): FieldErrors {
  const errors: FieldErrors = {};
  if (rule.kind === "domain" && !rule.zone.trim()) errors.scope = "cf.err.zoneRequired";
  if (rule.kind === "network") {
    if (!rule.network.trim()) errors.scope = "cf.err.networkRequired";
    else if (!rule.network.includes("/")) errors.scope = "cf.err.networkCidr";
  }
  rule.targets.forEach((target, i) => {
    if (!target.address.trim()) errors[`target${i}`] = "cf.err.addressRequired";
    if (target.protocol !== "plain" && !(target.serverName ?? "").trim()) {
      errors[`tls${i}`] = "cf.err.tlsRequired";
    }
  });
  return errors;
}

/** Create or edit one rule. Creating offers templates (default: none). */
export function ForwardRuleEditor({
  rule,
  rules,
  devices,
  groups,
  onSaved,
  onClose,
}: {
  /** Undefined: create a new rule. */
  rule?: ForwardRule;
  /** All saved rules, to skip the names offer when a network rule exists. */
  rules: ForwardRule[];
  devices: DeviceOption[];
  groups: Group[];
  onSaved: () => void;
  onClose: () => void;
}) {
  const { t, lang } = useI18n();
  const creating = !rule;
  const [draft, setDraft] = useState<ForwardRuleDraft>(() =>
    rule ? toDraft(rule) : blankRule(),
  );
  const [templates, setTemplates] = useState<ForwardTemplate[]>([]);
  const [templateKey, setTemplateKey] = useState("");
  const [tried, setTried] = useState(false);
  const [saving, setSaving] = useState(false);
  const [serverError, setServerError] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [withNames, setWithNames] = useState(true);

  useEffect(() => {
    if (!creating) return;
    const controller = new AbortController();
    api
      .forwardTemplates(controller.signal)
      .then(setTemplates)
      .catch(() => setTemplates([]));
    return () => controller.abort();
  }, [creating]);

  const template = templates.find((item) => item.key === templateKey);
  const errors = useMemo(() => validate(draft), [draft]);
  const shown: FieldErrors = tried ? errors : {};

  /** Rules a save creates: the form, plus a template's further rules. The extra
   *  rules follow the form's targets when they shared the first rule's. */
  const planned = useMemo<ForwardRuleDraft[]>(() => {
    if (!template) return [draft];
    const [first, ...rest] = template.rules;
    return [
      draft,
      ...rest.map((extra) =>
        first && sameTargets(extra.targets, first.targets)
          ? { ...toDraft(extra), targets: draft.targets }
          : toDraft(extra),
      ),
    ];
  }, [template, draft]);

  /** Domain rule with a private target and no network rule for it yet: offer
   *  one for device names. */
  const namesNet = useMemo(() => {
    if (draft.kind !== "domain") return null;
    if (template?.rules.some((item) => item.kind === "network")) return null;
    const others = rules.filter((item) => item.id !== rule?.id);
    return suggestedNamesNetwork(draft.targets, others);
  }, [draft.kind, draft.targets, template, rules, rule]);
  const extraNames = namesNet && withNames ? namesNetworkRule(draft, namesNet) : null;

  function patch(next: Partial<ForwardRuleDraft>) {
    setDraft((prev) => ({ ...prev, ...next }));
  }

  function patchTarget(index: number, next: Partial<ForwardTarget>) {
    setDraft((prev) => ({
      ...prev,
      targets: prev.targets.map((target, i) => (i === index ? { ...target, ...next } : target)),
    }));
  }

  function moveTarget(index: number, delta: number) {
    setDraft((prev) => {
      const targets = [...prev.targets];
      const to = index + delta;
      if (to < 0 || to >= targets.length) return prev;
      [targets[index], targets[to]] = [targets[to], targets[index]];
      return { ...prev, targets };
    });
  }

  function pickTemplate(key: string) {
    setTemplateKey(key);
    setServerError(null);
    const chosen = templates.find((item) => item.key === key);
    setDraft(chosen?.rules[0] ? toDraft(chosen.rules[0]) : blankRule());
  }

  function toggleIn(list: string[], value: string): string[] {
    return list.includes(value) ? list.filter((item) => item !== value) : [...list, value];
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setTried(true);
    if (Object.keys(errors).length > 0) return;
    setSaving(true);
    setServerError(null);
    let created = 0;
    try {
      if (rule) {
        await api.updateForwardRule(cleanRule({ ...draft, id: rule.id }));
        created += 1;
        if (extraNames) await api.createForwardRule(cleanRule(extraNames));
      } else {
        for (const item of extraNames ? [...planned, extraNames] : planned) {
          await api.createForwardRule(cleanRule(item));
          created += 1;
        }
      }
      onSaved();
    } catch (err) {
      const text = apiErrorText(err) ?? t("common.saveFailed");
      setServerError(
        created > 0 ? t("cf.editor.partialSaved", { n: created, error: text }) : text,
      );
      if (created > 0 && !rule) {
        // The first rules exist now: continue with what is left.
        setTemplateKey("");
        setDraft(planned[created]);
      }
    } finally {
      setSaving(false);
    }
  }

  const title = creating ? t("cf.editor.newTitle") : t("cf.editor.editTitle");
  const anyone = draft.devices.length === 0 && draft.groups.length === 0;

  return (
    <>
      <Modal open={!testing} onClose={onClose} title={title} variant="wide">
        <WriteGuard>
          <form className={styles.editor} onSubmit={save} noValidate>
            {creating ? (
              <div className={styles.formField}>
                <label className={styles.fieldLabel} htmlFor="cf-template">
                  {t("cf.editor.template")}
                </label>
                <select
                  id="cf-template"
                  className={styles.select}
                  value={templateKey}
                  onChange={(event) => pickTemplate(event.target.value)}
                >
                  <option value="">{t("cf.editor.noTemplate")}</option>
                  {templates.map((item) => (
                    <option key={item.key} value={item.key}>
                      {item.label[lang] ?? item.label.de}
                    </option>
                  ))}
                </select>
                {template ? (
                  <div className={styles.preview}>
                    <p className={styles.previewLead}>
                      {template.description[lang] ?? template.description.de}
                    </p>
                    <p className={styles.previewHead}>
                      {planned.length === 1
                        ? t("cf.editor.previewOne")
                        : t("cf.editor.previewMany", { n: planned.length })}
                    </p>
                    <ul className={styles.previewList}>
                      {planned.map((item, i) => (
                        <li key={i}>
                          <span className={styles.tag}>
                            {item.kind === "domain" ? t("cf.kind.domain") : t("cf.kind.network")}
                          </span>
                          <span className={styles.mono}>
                            {item.kind === "domain" ? item.zone : item.network}
                          </span>
                          <span aria-hidden="true">→</span>
                          <span className={styles.mono}>
                            {item.targets.map((target) => target.address).join(", ") || "?"}
                          </span>
                        </li>
                      ))}
                    </ul>
                    {planned.length > 1 ? (
                      <p className={styles.fieldHint}>{t("cf.editor.previewHint")}</p>
                    ) : null}
                  </div>
                ) : null}
              </div>
            ) : null}

            <div className={styles.formField}>
              <span className={styles.fieldLabel}>{t("cf.editor.kind")}</span>
              <div className={styles.segmented} role="radiogroup" aria-label={t("cf.editor.kind")}>
                {(["domain", "network"] as const).map((kind) => (
                  <button
                    key={kind}
                    type="button"
                    role="radio"
                    aria-checked={draft.kind === kind}
                    data-on={draft.kind === kind || undefined}
                    onClick={() => patch({ kind })}
                  >
                    {kind === "domain" ? t("cf.kind.domain") : t("cf.kind.networkLong")}
                  </button>
                ))}
              </div>
            </div>

            <div className={styles.formField}>
              <label className={styles.fieldLabel} htmlFor="cf-scope">
                {draft.kind === "domain" ? t("cf.editor.zone") : t("cf.editor.network")}
              </label>
              <input
                id="cf-scope"
                className={styles.input}
                data-invalid={shown.scope ? true : undefined}
                value={draft.kind === "domain" ? draft.zone : draft.network}
                onChange={(event) =>
                  patch(
                    draft.kind === "domain"
                      ? { zone: event.target.value }
                      : { network: event.target.value },
                  )
                }
                placeholder={draft.kind === "domain" ? "fritz.box" : "192.168.178.0/24"}
                autoComplete="off"
                spellCheck={false}
              />
              {shown.scope ? (
                <p className={styles.fieldError}>{t(shown.scope)}</p>
              ) : (
                <p className={styles.fieldHint}>
                  {draft.kind === "domain" ? t("cf.editor.zoneHint") : t("cf.editor.networkHint")}
                </p>
              )}
            </div>

            <div className={styles.formField}>
              <span className={styles.fieldLabel}>{t("cf.editor.targets")}</span>
              <ol className={styles.targetList}>
                {draft.targets.map((target, i) => (
                  <li key={i} className={styles.targetItem}>
                    <div className={styles.targetHead}>
                      <span className={styles.targetIndex}>
                        {i === 0 ? t("cf.editor.primary") : t("cf.editor.fallbackN", { n: i })}
                      </span>
                      <div
                        className={styles.segmentedSmall}
                        role="radiogroup"
                        aria-label={t("cf.editor.protocol")}
                      >
                        {PROTOCOLS.map((protocol) => (
                          <button
                            key={protocol}
                            type="button"
                            role="radio"
                            aria-checked={target.protocol === protocol}
                            data-on={target.protocol === protocol || undefined}
                            onClick={() => patchTarget(i, { protocol })}
                          >
                            {protocolLabel(protocol)}
                          </button>
                        ))}
                      </div>
                      <div className={styles.targetTools}>
                        <button
                          type="button"
                          className={styles.iconButton}
                          aria-label={t("cf.editor.moveUp")}
                          title={t("cf.editor.moveUp")}
                          disabled={i === 0}
                          onClick={() => moveTarget(i, -1)}
                        >
                          ↑
                        </button>
                        <button
                          type="button"
                          className={styles.iconButton}
                          aria-label={t("cf.editor.moveDown")}
                          title={t("cf.editor.moveDown")}
                          disabled={i === draft.targets.length - 1}
                          onClick={() => moveTarget(i, 1)}
                        >
                          ↓
                        </button>
                        <button
                          type="button"
                          className={styles.iconButton}
                          aria-label={t("cf.editor.removeTarget")}
                          title={t("cf.editor.removeTarget")}
                          disabled={draft.targets.length === 1}
                          onClick={() =>
                            patch({ targets: draft.targets.filter((_, j) => j !== i) })
                          }
                        >
                          ✕
                        </button>
                      </div>
                    </div>
                    <div className={styles.targetFields}>
                      <input
                        className={styles.input}
                        data-invalid={shown[`target${i}`] ? true : undefined}
                        value={target.address}
                        onChange={(event) => patchTarget(i, { address: event.target.value })}
                        placeholder={
                          target.protocol === "plain"
                            ? "192.168.178.1"
                            : target.protocol === "dot"
                              ? "10.0.0.53:853"
                              : "10.0.0.53:443"
                        }
                        aria-label={t("cf.editor.address")}
                        autoComplete="off"
                        spellCheck={false}
                      />
                      {target.protocol !== "plain" ? (
                        <input
                          className={styles.input}
                          data-invalid={shown[`tls${i}`] ? true : undefined}
                          value={target.serverName ?? ""}
                          onChange={(event) => patchTarget(i, { serverName: event.target.value })}
                          placeholder={t("cf.editor.tlsPlaceholder")}
                          aria-label={t("cf.editor.tlsName")}
                          autoComplete="off"
                          spellCheck={false}
                        />
                      ) : null}
                      {target.protocol === "doh" ? (
                        <input
                          className={styles.input}
                          value={target.path ?? ""}
                          onChange={(event) => patchTarget(i, { path: event.target.value })}
                          placeholder="/dns-query"
                          aria-label={t("cf.editor.dohPath")}
                          autoComplete="off"
                          spellCheck={false}
                        />
                      ) : null}
                    </div>
                    {shown[`target${i}`] || shown[`tls${i}`] ? (
                      <p className={styles.fieldError}>
                        {t((shown[`target${i}`] ?? shown[`tls${i}`])!)}
                      </p>
                    ) : null}
                  </li>
                ))}
              </ol>
              <button
                type="button"
                className={styles.linkButton}
                disabled={draft.targets.length >= MAX_TARGETS}
                onClick={() => patch({ targets: [...draft.targets, blankTarget()] })}
              >
                {t("cf.editor.addFallback")}
              </button>
              <p className={styles.fieldHint}>
                {draft.targets.length >= MAX_TARGETS
                  ? t("cf.editor.maxTargets", { n: MAX_TARGETS })
                  : t("cf.editor.targetsHint")}
              </p>
            </div>

            <div className={styles.formField}>
              <span className={styles.fieldLabel}>{t("cf.editor.appliesTo")}</span>
              <div className={styles.chips}>
                <button
                  type="button"
                  className={styles.chip}
                  data-on={anyone || undefined}
                  aria-pressed={anyone}
                  onClick={() => patch({ devices: [], groups: [] })}
                >
                  {t("cf.appliesAll")}
                </button>
                {groups.map((group) => (
                  <button
                    key={`g:${group.id}`}
                    type="button"
                    className={styles.chip}
                    data-on={draft.groups.includes(group.id) || undefined}
                    aria-pressed={draft.groups.includes(group.id)}
                    onClick={() => patch({ groups: toggleIn(draft.groups, group.id) })}
                  >
                    <span className={styles.chipKind}>{t("cf.editor.group")}</span>
                    {group.name}
                  </button>
                ))}
                {devices.map((device) => (
                  <button
                    key={`d:${device.target}`}
                    type="button"
                    className={styles.chip}
                    data-on={draft.devices.includes(device.target) || undefined}
                    aria-pressed={draft.devices.includes(device.target)}
                    title={device.target}
                    onClick={() => patch({ devices: toggleIn(draft.devices, device.target) })}
                  >
                    {device.name}
                  </button>
                ))}
              </div>
              <p className={styles.fieldHint}>{t("cf.editor.appliesHint")}</p>
            </div>

            <div className={styles.switches}>
              <SwitchRow
                label={t("cf.editor.filter")}
                hint={t("cf.editor.filterHint")}
                checked={draft.filter}
                onChange={(filter) => patch({ filter })}
              />
              <SwitchRow
                label={t("cf.editor.dnssec")}
                hint={t("cf.editor.dnssecHint")}
                checked={draft.dnssec}
                onChange={(dnssec) => patch({ dnssec })}
              />
              {namesNet ? (
                <SwitchRow
                  label={t("cf.editor.withNames")}
                  hint={t("cf.editor.withNamesHint", { net: namesNet })}
                  checked={withNames}
                  onChange={setWithNames}
                />
              ) : null}
              {draft.kind === "network" ? (
                <SwitchRow
                  label={t("cf.editor.namesInLog")}
                  hint={t("cf.editor.namesInLogHint")}
                  checked={draft.namesInLog}
                  onChange={(namesInLog) => patch({ namesInLog })}
                />
              ) : null}
            </div>

            <div className={styles.twoCol}>
              <div className={styles.formField}>
                <label className={styles.fieldLabel} htmlFor="cf-name">
                  {t("cf.editor.name")}
                </label>
                <input
                  id="cf-name"
                  className={styles.input}
                  value={draft.name}
                  onChange={(event) => patch({ name: event.target.value })}
                  placeholder={t("cf.editor.namePlaceholder")}
                  autoComplete="off"
                />
              </div>
              <div className={styles.formField}>
                <label className={styles.fieldLabel} htmlFor="cf-note">
                  {t("cf.editor.note")}
                </label>
                <input
                  id="cf-note"
                  className={styles.input}
                  value={draft.note}
                  onChange={(event) => patch({ note: event.target.value })}
                  placeholder={t("cf.editor.notePlaceholder")}
                  autoComplete="off"
                />
              </div>
            </div>

            {serverError ? (
              <p className={styles.banner} role="alert">
                {serverError}
              </p>
            ) : tried && Object.keys(errors).length > 0 ? (
              <p className={styles.fieldError} role="alert">
                {t("cf.err.fixFields")}
              </p>
            ) : null}

            <div className={styles.dialogActions}>
              <button
                type="button"
                className={styles.ghostButton}
                onClick={() => {
                  setTried(true);
                  if (Object.keys(errors).length === 0) setTesting(true);
                }}
              >
                {t("cf.test.action")}
              </button>
              <span className={styles.spacer} />
              <button type="button" className={styles.ghostButton} onClick={onClose}>
                {t("cf.cancel")}
              </button>
              <button type="submit" className={styles.primaryButton} disabled={saving}>
                {saving
                  ? t("cf.saving")
                  : planned.length > 1
                    ? t("cf.editor.saveMany", { n: planned.length })
                    : t("cf.save")}
              </button>
            </div>
          </form>
        </WriteGuard>
      </Modal>
      {testing ? (
        <ForwardTestDialog
          rule={rule ? { ...draft, id: rule.id } : draft}
          onClose={() => setTesting(false)}
        />
      ) : null}
    </>
  );
}

function SwitchRow({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <div className={styles.switchRow}>
      <div>
        <p className={styles.switchLabel}>{label}</p>
        <p className={styles.fieldHint}>{hint}</p>
      </div>
      <Toggle label={label} checked={checked} onChange={onChange} />
    </div>
  );
}
