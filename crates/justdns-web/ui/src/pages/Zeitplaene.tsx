// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useState, type FormEvent, type ReactNode } from "react";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import {
  EffectiveLists,
  PolicyDeltaEditor,
  effectiveLists,
  serviceObjects,
} from "../components/PolicyDeltaEditor";
import {
  ApiError,
  api,
  emptyDelta,
  WEEKDAYS,
  type ClientsView,
  type PolicyDelta,
  type Schedule,
  type ScheduleDraft,
  type ScheduleMode,
  type ScheduleScope,
  type SchedulesView,
  type Weekday,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import styles from "./Zeitplaene.module.css";

function errorKey(error: unknown): MessageKey {
  if (error instanceof ApiError) {
    if (error.status === 400) return "schedules.badInput";
    if (error.status === 404) return "common.notFound";
  }
  return "common.saveFailed";
}

/** A blank schedule to start from: a weeknight pause, all weekdays off so the
 *  user has to choose at least one before saving. */
function blankDraft(): ScheduleDraft {
  return {
    name: "",
    enabled: true,
    days: ["mon", "tue", "wed", "thu", "fri"],
    start: "22:00",
    end: "07:00",
    target: { scope: "global" },
    effect: { mode: "pause", delta: emptyDelta() },
  };
}

/** True when the window runs past midnight (end at or before start). */
function isOvernight(start: string, end: string): boolean {
  return end <= start;
}

/** Minutes since midnight from "HH:MM". */
function minutesOf(time: string): number {
  const [h, m] = time.split(":").map((part) => Number.parseInt(part, 10));
  return (Number.isFinite(h) ? h : 0) * 60 + (Number.isFinite(m) ? m : 0);
}

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

type Span = { from: number; to: number };

/** Per weekday the covered minute spans. An overnight window runs to midnight on
 *  its start day and continues on the next day. */
function spansByDay(days: Weekday[], start: string, end: string): Map<Weekday, Span[]> {
  const out = new Map<Weekday, Span[]>(WEEKDAYS.map((d) => [d, []]));
  const a = minutesOf(start);
  const b = minutesOf(end);
  for (const day of days) {
    if (!isOvernight(start, end)) {
      out.get(day)!.push({ from: a, to: b });
      continue;
    }
    out.get(day)!.push({ from: a, to: 1440 });
    if (b > 0) {
      const next = WEEKDAYS[(WEEKDAYS.indexOf(day) + 1) % 7];
      out.get(next)!.push({ from: 0, to: b });
    }
  }
  return out;
}

/** Weekday and minute of "now" in the server time zone. */
function nowIn(timezone: string): { day: Weekday; minute: number } | null {
  try {
    const parts = new Intl.DateTimeFormat("en-US", {
      timeZone: timezone,
      weekday: "short",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).formatToParts(new Date());
    const get = (type: string) => parts.find((p) => p.type === type)?.value ?? "";
    const day = get("weekday").slice(0, 3).toLowerCase() as Weekday;
    if (!WEEKDAYS.includes(day)) return null;
    return { day, minute: Number(get("hour")) * 60 + Number(get("minute")) };
  } catch {
    return null;
  }
}

/** One schedule as seven day tracks over 24 hours, with a now marker. */
function WeekTimeline({
  days,
  start,
  end,
  mode,
  off,
  compact,
}: {
  days: Weekday[];
  start: string;
  end: string;
  mode: ScheduleMode;
  off?: boolean;
  compact?: boolean;
}) {
  const { t } = useI18n();
  const { settings } = useSettings();
  const spans = spansByDay(days, start, end);
  const now = nowIn(settings.timezone);
  return (
    <div
      className={styles.week}
      data-mode={mode}
      data-off={off || undefined}
      data-compact={compact || undefined}
      aria-hidden="true"
    >
      {WEEKDAYS.map((day) => {
        const covered = spans.get(day)!;
        return (
          <div key={day} className={styles.weekRow} data-on={covered.length > 0 || undefined}>
            <span className={styles.weekDay}>{t(`schedules.dayShort.${day}` as MessageKey)}</span>
            <span className={styles.track}>
              {covered.map((span, i) => (
                <i
                  key={i}
                  style={{
                    left: `${(span.from / 1440) * 100}%`,
                    width: `${((span.to - span.from) / 1440) * 100}%`,
                  }}
                />
              ))}
              {now && now.day === day ? (
                <b className={styles.now} style={{ left: `${(now.minute / 1440) * 100}%` }} />
              ) : null}
            </span>
          </div>
        );
      })}
      <div className={styles.axis}>
        <span />
        <span className={styles.axisTicks}>
          <span>0</span>
          <span>6</span>
          <span>12</span>
          <span>18</span>
          <span>24</span>
        </span>
      </div>
    </div>
  );
}

const ICON = {
  plus: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 5v14M5 12h14" />
    </svg>
  ),
  edit: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 20h4L19 9l-4-4L4 16v4z" />
      <path d="m13.5 6.5 4 4" />
    </svg>
  ),
  trash: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 7h16M10 11v6M14 11v6" />
      <path d="M6 7l1 13h10l1-13M9 7V4h6v3" />
    </svg>
  ),
};

export function Zeitplaene() {
  const { t } = useI18n();
  const { canEdit } = useAuth();
  const [view, setView] = useState<SchedulesView | null>(null);
  const [clients, setClients] = useState<ClientsView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());
  // The id of the schedule being edited, "new" while the add form is open, or
  // null when nothing is open.
  const [editing, setEditing] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<Schedule | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    Promise.all([api.schedules(controller.signal), api.clients(controller.signal)])
      .then(([schedules, clientsView]) => {
        setView(schedules);
        setClients(clientsView);
      })
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(t("schedules.loadFailed"));
      });
    return () => controller.abort();
  }, [t]);

  function mark(key: string, on: boolean) {
    setPending((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }

  async function run(key: string, action: () => Promise<SchedulesView>): Promise<boolean> {
    mark(key, true);
    setError(null);
    try {
      setView(await action());
      return true;
    } catch (err) {
      setError(t(errorKey(err)));
      return false;
    } finally {
      mark(key, false);
    }
  }

  const schedules = view?.schedules ?? [];
  const activeCount = schedules.filter((s) => s.enabled).length;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>
            {t("schedules.title")}
            <InfoHint label={t("schedules.title")} text={t("schedules.hint")} />
          </h1>
          <p className={styles.say}>
            {view && schedules.length > 0
              ? rich(t(schedules.length === 1 ? "schedules.sentenceOne" : "schedules.sentence", { n: "§0§", on: "§1§" }), [
                  schedules.length,
                  activeCount,
                ])
              : t("schedules.lead")}
          </p>
        </div>
        {canEdit && view ? (
          <div className={styles.headActions}>
            <button
              type="button"
              className={styles.btn}
              onClick={() => setEditing(editing === "new" ? null : "new")}
              aria-expanded={editing === "new"}
            >
              {ICON.plus}
              {t("schedules.new")}
            </button>
          </div>
        ) : null}
      </header>

      {error && (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      )}

      {schedules.length > 0 ? (
        <p className={styles.legend}>
          <span>
            <i data-mode="pause" />
            {t("schedules.effect.pause")}
          </span>
          <span>
            <i data-mode="block" />
            {t("schedules.effect.block")}
          </span>
          <span>
            <i data-mode="now" />
            {t("schedules.legendNow")}
          </span>
        </p>
      ) : null}

      <WriteGuard>
        <section className={styles.card} aria-label={t("schedules.title")}>
          {editing === "new" && clients && (
            <div className={styles.composer}>
              <ScheduleEditor
                key="new"
                draft={blankDraft()}
                clients={clients}
                busy={pending.has("add")}
                submitLabel={t("schedules.add")}
                title={t("schedules.new")}
                onCancel={() => setEditing(null)}
                onSave={(draft) =>
                  run("add", () => api.addSchedule(draft)).then((ok) => {
                    if (ok) setEditing(null);
                  })
                }
              />
            </div>
          )}

          {view === null ? (
            error ? null : (
              <div className={styles.skeleton} aria-hidden="true">
                <i />
                <i />
              </div>
            )
          ) : schedules.length === 0 ? (
            editing === "new" ? null : (
              <div className={styles.empty}>
                <svg className={styles.art} viewBox="0 0 120 60" aria-hidden="true">
                  <path d="M10 14h100M10 26h100M10 38h100M10 50h100" strokeDasharray="2 5" />
                  <path d="M70 14h30M8 26h22M70 38h30" strokeWidth="5" />
                  <circle cx="44" cy="30" r="13" />
                  <path d="M44 23v7l5 3" />
                </svg>
                <h3>{t("schedules.emptyTitle")}</h3>
                <p>{t("schedules.emptyBody")}</p>
                {canEdit ? (
                  <button type="button" className={styles.btn} onClick={() => setEditing("new")}>
                    {ICON.plus}
                    {t("schedules.new")}
                  </button>
                ) : null}
              </div>
            )
          ) : (
            <ul className={styles.rows}>
              {schedules.map((schedule) => {
                const isEditing = editing === schedule.id;
                return (
                  <li
                    key={schedule.id}
                    className={styles.rowItem}
                    data-editing={isEditing || undefined}
                  >
                    {isEditing && clients ? (
                      <ScheduleEditor
                        draft={schedule}
                        clients={clients}
                        busy={pending.has(`edit:${schedule.id}`)}
                        submitLabel={t("schedules.update")}
                        title={schedule.name}
                        onCancel={() => setEditing(null)}
                        onSave={(draft) =>
                          run(`edit:${schedule.id}`, () =>
                            api.editSchedule({ ...draft, id: schedule.id }),
                          ).then((ok) => {
                            if (ok) setEditing(null);
                          })
                        }
                      />
                    ) : (
                      <ScheduleRow
                        schedule={schedule}
                        clients={clients}
                        busy={pending.has(`toggle:${schedule.id}`)}
                        onToggle={(enabled) =>
                          run(`toggle:${schedule.id}`, () =>
                            api.editSchedule({ ...schedule, enabled }),
                          )
                        }
                        onEdit={() => setEditing(schedule.id)}
                        onDelete={() => setConfirming(schedule)}
                      />
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      </WriteGuard>

      {confirming && (
        <ConfirmDialog
          title={t("schedules.confirmTitle")}
          body={t("schedules.confirmBody", { name: confirming.name })}
          confirmLabel={t("schedules.delete")}
          cancelLabel={t("schedules.cancel")}
          busy={pending.has(`remove:${confirming.id}`)}
          onCancel={() => setConfirming(null)}
          onConfirm={() =>
            run(`remove:${confirming.id}`, () => api.removeSchedule(confirming.id)).then((ok) => {
              if (ok) setConfirming(null);
            })
          }
        />
      )}
    </div>
  );
}

/** The display name of a schedule's target, for the summary line. */
function targetName(schedule: Schedule, clients: ClientsView | null): string {
  if (schedule.target.scope === "global") return "";
  const id = schedule.target.id ?? "";
  if (schedule.target.scope === "group") {
    return clients?.groups.find((g) => g.id === id)?.name ?? id;
  }
  return clients?.clients.find((c) => c.target === id)?.name ?? id;
}

/** One schedule, collapsed: switch, name, effect and target, the week as day
 *  tracks, and edit/delete actions. */
function ScheduleRow({
  schedule,
  clients,
  busy,
  onToggle,
  onEdit,
  onDelete,
}: {
  schedule: Schedule;
  clients: ClientsView | null;
  busy: boolean;
  onToggle: (enabled: boolean) => void;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const { t } = useI18n();
  const overnight = isOvernight(schedule.start, schedule.end);
  const scopeName = targetName(schedule, clients);

  return (
    <div className={styles.row} data-off={!schedule.enabled || undefined}>
      <div className={styles.rowSwitch}>
        <Toggle
          label={t("schedules.enabledAria", { name: schedule.name })}
          checked={schedule.enabled}
          onChange={onToggle}
          disabled={busy}
        />
      </div>
      <div className={styles.rowMain}>
        <b className={styles.rowName}>{schedule.name}</b>
        <span className={styles.rowMeta}>
          <span className={styles.effect} data-mode={schedule.effect.mode}>
            {t(`schedules.effect.${schedule.effect.mode}` as MessageKey)}
          </span>
          <span className={styles.target}>
            {schedule.target.scope === "global"
              ? t("schedules.targetGlobalSummary")
              : t(
                  schedule.target.scope === "group"
                    ? "schedules.targetGroupSummary"
                    : "schedules.targetDeviceSummary",
                  { name: scopeName },
                )}
          </span>
        </span>
        <span className={styles.window}>
          <span className={styles.mono}>
            {t("schedules.windowRange", { start: schedule.start, end: schedule.end })}
          </span>
          {overnight && <span className={styles.tag}>{t("schedules.overnightTag")}</span>}
        </span>
        <span className={styles.srOnly}>
          {schedule.days.map((d) => t(`schedules.day.${d}` as MessageKey)).join(", ")}
        </span>
      </div>
      <WeekTimeline
        days={schedule.days}
        start={schedule.start}
        end={schedule.end}
        mode={schedule.effect.mode}
        off={!schedule.enabled}
      />
      <div className={styles.rowActions}>
        <button
          type="button"
          className={styles.iconBtn}
          onClick={onEdit}
          aria-label={`${t("schedules.edit")}: ${schedule.name}`}
          title={t("schedules.edit")}
        >
          {ICON.edit}
        </button>
        <button
          type="button"
          className={styles.iconBtn}
          data-danger
          onClick={onDelete}
          aria-label={`${t("schedules.delete")}: ${schedule.name}`}
          title={t("schedules.delete")}
        >
          {ICON.trash}
        </button>
      </div>
    </div>
  );
}

const PRESETS: Array<{ key: MessageKey; days: Weekday[] }> = [
  { key: "schedules.presetWeekdays", days: ["mon", "tue", "wed", "thu", "fri"] },
  { key: "schedules.presetWeekend", days: ["sat", "sun"] },
  { key: "schedules.presetDaily", days: [...WEEKDAYS] },
];

/** The add/edit form for one schedule: name, on/off, weekdays, the time window
 *  with a live week preview, the target scope and, for a block, the delta. */
function ScheduleEditor({
  draft,
  clients,
  busy,
  submitLabel,
  title,
  onCancel,
  onSave,
}: {
  draft: ScheduleDraft;
  clients: ClientsView;
  busy: boolean;
  submitLabel: string;
  title: string;
  onCancel: () => void;
  onSave: (draft: ScheduleDraft) => void;
}) {
  const { t } = useI18n();
  const { settings } = useSettings();
  const [name, setName] = useState(draft.name);
  const [enabled, setEnabled] = useState(draft.enabled);
  const [days, setDays] = useState<Weekday[]>(draft.days);
  const [start, setStart] = useState(draft.start);
  const [end, setEnd] = useState(draft.end);
  const [scope, setScope] = useState<ScheduleScope>(draft.target.scope);
  const [targetId, setTargetId] = useState<string>(draft.target.id ?? "");
  const [mode, setMode] = useState<ScheduleMode>(draft.effect.mode);
  const [delta, setDelta] = useState<PolicyDelta>(draft.effect.delta ?? emptyDelta());

  const lists = clients.lists;
  const services = serviceObjects(clients.services);
  const catalogue = [...lists, ...services];
  const groups = clients.groups;
  const devices = clients.clients.filter((c) => c.known);

  // What is already on for the chosen target, so the delta editor shows what
  // "inherit" means and the summary reflects the net result while the window is
  // open. The schedule's own delta layers on top of this.
  function baseDeltas(): PolicyDelta[] {
    if (scope === "group") {
      const group = groups.find((g) => g.id === targetId);
      return group?.policy ? [group.policy] : [];
    }
    if (scope === "device") {
      const device = devices.find((d) => d.target === targetId);
      const groupDelta = groups.find((g) => g.id === device?.group)?.policy;
      const chain: PolicyDelta[] = [];
      if (groupDelta) chain.push(groupDelta);
      if (device?.policy) chain.push(device.policy);
      return chain;
    }
    return [];
  }

  const base = baseDeltas();
  const inherited = effectiveLists(catalogue, base);
  const active = effectiveLists(catalogue, [...base, delta]);
  const overnight = isOvernight(start, end);

  function toggleDay(day: Weekday) {
    setDays((prev) =>
      prev.includes(day) ? prev.filter((d) => d !== day) : [...prev, day],
    );
  }

  const canSave = name.trim() !== "" && days.length > 0 && (scope === "global" || targetId !== "");
  const samePreset = (preset: Weekday[]) =>
    preset.length === days.length && preset.every((d) => days.includes(d));

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!canSave) return;
    // Keep weekdays in canonical order regardless of click order.
    const orderedDays = WEEKDAYS.filter((d) => days.includes(d));
    onSave({
      name: name.trim(),
      enabled,
      days: orderedDays,
      start,
      end,
      target: scope === "global" ? { scope } : { scope, id: targetId },
      effect:
        mode === "pause"
          ? { mode: "pause", delta: emptyDelta() }
          : { mode: "block", delta },
    });
  }

  return (
    <form className={styles.editor} onSubmit={submit}>
      <h2 className={styles.editorTitle}>{title}</h2>

      <div className={styles.editorTop}>
        <label className={styles.field}>
          <span className={styles.label}>{t("schedules.nameLabel")}</span>
          <input
            className={styles.inp}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={t("schedules.namePlaceholder")}
            autoComplete="off"
            autoFocus
          />
        </label>
        <div className={styles.enabledField}>
          <span className={styles.label}>{t("schedules.enabledLabel")}</span>
          <Toggle label={t("schedules.enabledLabel")} checked={enabled} onChange={setEnabled} />
        </div>
      </div>

      <div className={styles.whenGrid}>
        <div className={styles.whenInputs}>
          <fieldset className={styles.fieldset}>
            <legend className={styles.label}>{t("schedules.daysLabel")}</legend>
            <div className={styles.dayPicker} role="group" aria-label={t("schedules.daysLabel")}>
              {WEEKDAYS.map((day) => (
                <button
                  key={day}
                  type="button"
                  className={styles.dayToggle}
                  aria-pressed={days.includes(day)}
                  aria-label={t(`schedules.day.${day}` as MessageKey)}
                  onClick={() => toggleDay(day)}
                >
                  {t(`schedules.dayShort.${day}` as MessageKey)}
                </button>
              ))}
            </div>
            <div className={styles.presets}>
              {PRESETS.map((preset) => (
                <button
                  key={preset.key}
                  type="button"
                  className={styles.chip}
                  aria-pressed={samePreset(preset.days)}
                  onClick={() => setDays([...preset.days])}
                >
                  {t(preset.key)}
                </button>
              ))}
            </div>
          </fieldset>

          <div className={styles.times}>
            <label className={styles.field}>
              <span className={styles.label}>{t("schedules.startLabel")}</span>
              <input
                className={styles.inp}
                data-time
                type="time"
                value={start}
                onChange={(e) => setStart(e.target.value)}
                required
              />
            </label>
            <label className={styles.field}>
              <span className={styles.label}>{t("schedules.endLabel")}</span>
              <input
                className={styles.inp}
                data-time
                type="time"
                value={end}
                onChange={(e) => setEnd(e.target.value)}
                required
              />
            </label>
          </div>
          <p className={styles.hint}>
            {overnight ? t("schedules.overnightHint") : t("schedules.sameDayHint")}{" "}
            <span className={styles.faint}>{t("schedules.tzNote", { tz: settings.timezone })}</span>
          </p>
        </div>

        <div className={styles.preview}>
          <span className={styles.label}>{t("schedules.previewLabel")}</span>
          <WeekTimeline days={days} start={start} end={end} mode={mode} off={!enabled} />
        </div>
      </div>

      <div className={styles.targetRow}>
        <span className={styles.label} id="sched-scope">
          {t("schedules.targetLabel")}
        </span>
        <div className={styles.seg} role="group" aria-labelledby="sched-scope">
          {(["global", "group", "device"] as ScheduleScope[]).map((s) => (
            <button
              key={s}
              type="button"
              aria-pressed={scope === s}
              onClick={() => {
                setScope(s);
                setTargetId("");
              }}
            >
              {t(`schedules.scope.${s}` as MessageKey)}
            </button>
          ))}
        </div>
        {scope === "group" &&
          (groups.length === 0 ? (
            <span className={styles.pickerEmpty}>{t("schedules.noGroups")}</span>
          ) : (
            <select
              className={styles.select}
              value={targetId}
              onChange={(e) => setTargetId(e.target.value)}
              aria-label={t("schedules.groupLabel")}
            >
              <option value="">{t("schedules.pickOne")}</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>
          ))}
        {scope === "device" &&
          (devices.length === 0 ? (
            <span className={styles.pickerEmpty}>{t("schedules.noDevices")}</span>
          ) : (
            <select
              className={styles.select}
              value={targetId}
              onChange={(e) => setTargetId(e.target.value)}
              aria-label={t("schedules.deviceLabel")}
            >
              <option value="">{t("schedules.pickOne")}</option>
              {devices.map((d) => (
                <option key={d.target} value={d.target}>
                  {d.name ?? d.target} ({d.target})
                </option>
              ))}
            </select>
          ))}
      </div>

      <fieldset className={styles.fieldset}>
        <legend className={styles.label}>
          {t("schedules.effectLabel")}
          <InfoHint label={t("schedules.effectLabel")} text={t("schedules.effectHint")} />
        </legend>
        <div className={styles.choice} role="radiogroup" aria-label={t("schedules.effectLabel")}>
          {(["pause", "block"] as ScheduleMode[]).map((m) => (
            <label key={m} data-mode={m}>
              <input
                type="radio"
                name={`effect-${title}`}
                checked={mode === m}
                onChange={() => setMode(m)}
              />
              <b>{t(`schedules.effect.${m}` as MessageKey)}</b>
              <span>
                {t(m === "pause" ? "schedules.effectPauseDesc" : "schedules.effectBlockDesc")}
              </span>
            </label>
          ))}
        </div>
      </fieldset>

      {mode === "block" && (
        <>
          <PolicyDeltaEditor
            lists={lists}
            services={services}
            inherited={inherited}
            delta={delta}
            onChange={setDelta}
          />
          <EffectiveLists lists={catalogue} active={active} />
        </>
      )}

      <div className={styles.editorActions}>
        <button className={styles.btnGhost} type="button" onClick={onCancel} disabled={busy}>
          {t("schedules.cancel")}
        </button>
        <button
          className={styles.btn}
          type="submit"
          disabled={busy || !canSave}
          data-busy={busy || undefined}
        >
          {submitLabel}
        </button>
      </div>
    </form>
  );
}
