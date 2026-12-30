// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { Modal } from "../components/Modal";
import { ShellEditor } from "../components/ShellEditor";
import {
  api,
  apiErrorText,
  type ConnectHost,
  type ConnectScript,
  type ConnectScriptInput,
  type ConnectScriptParam,
  type ConnectRunStatus,
  type ConnectScriptShell,
  type ConnectCronSchedule,
  type ConnectStreamEvent,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./ConnectScripts.module.css";

/* ------------------------------------------------------------------ */
/*  CronBuilder                                                        */
/* ------------------------------------------------------------------ */

type CronFrequency = "daily" | "weekly" | "monthly" | "hourly";

const CRON_DAYS = [1, 2, 3, 4, 5, 6, 0];

function parseCron(expr: string): { freq: CronFrequency; minute: number; hour: number; days: number[]; monthDay: number } {
  const parts = expr.split(" ");
  const minute = Number(parts[0]) || 0;
  const hour = Number(parts[1]) || 0;
  if (parts[2] !== "*") return { freq: "monthly", minute, hour, days: [], monthDay: Number(parts[2]) || 1 };
  if (parts[4] !== "*") {
    const days = parts[4].split(",").map(Number);
    return { freq: "weekly", minute, hour, days, monthDay: 1 };
  }
  if (parts[1] === "*") return { freq: "hourly", minute, hour: 0, days: [], monthDay: 1 };
  return { freq: "daily", minute, hour, days: [], monthDay: 1 };
}

function toCron(freq: CronFrequency, minute: number, hour: number, days: number[], monthDay: number): string {
  switch (freq) {
    case "hourly": return `${minute} * * * *`;
    case "daily": return `${minute} ${hour} * * *`;
    case "weekly": return `${minute} ${hour} * * ${days.length ? days.join(",") : "*"}`;
    case "monthly": return `${minute} ${hour} ${monthDay} * *`;
  }
}

function CronBuilder({
  value,
  onChange,
}: {
  value: CronSchedule | null;
  onChange: (v: CronSchedule | null) => void;
}) {
  const { t } = useI18n();
  const DAY_KEYS = [
    "connect.script.cron.mo", "connect.script.cron.tu", "connect.script.cron.we",
    "connect.script.cron.th", "connect.script.cron.fr", "connect.script.cron.sa", "connect.script.cron.su",
  ] as const;
  const enabled = !!value;
  const parsed = value ? parseCron(value.expression) : { freq: "daily" as CronFrequency, minute: 0, hour: 0, days: [] as number[], monthDay: 1 };
  const [freq, setFreq] = useState<CronFrequency>(parsed.freq);
  const [minute, setMinute] = useState(parsed.minute);
  const [hour, setHour] = useState(parsed.hour);
  const [days, setDays] = useState<number[]>(parsed.days);
  const [monthDay, setMonthDay] = useState(parsed.monthDay);

  function emit(f = freq, m = minute, h = hour, d = days, md = monthDay) {
    if (!value) return;
    onChange({ ...value, expression: toCron(f, m, h, d, md) });
  }

  return (
    <div className={styles.cronBuilder}>
      <div className={styles.cronRow}>
        <label className={styles.cronLabel}>
          <input
            type="checkbox"
            checked={enabled}
            onChange={(e) => {
              if (e.target.checked) onChange({ expression: toCron(freq, minute, hour, days, monthDay), enabled: true, targetHosts: [] });
              else onChange(null);
            }}
          />
          {" "}{t("connect.script.cron.active")}
        </label>
      </div>
      {enabled ? (
        <>
          <div className={styles.cronRow}>
            <span className={styles.cronLabel}>{t("connect.script.cron.frequency")}</span>
            <select
              className={styles.cronSelect}
              value={freq}
              onChange={(e) => { const f = e.target.value as CronFrequency; setFreq(f); emit(f); }}
            >
              <option value="hourly">{t("connect.script.cron.hourly")}</option>
              <option value="daily">{t("connect.script.cron.daily")}</option>
              <option value="weekly">{t("connect.script.cron.weekly")}</option>
              <option value="monthly">{t("connect.script.cron.monthly")}</option>
            </select>
          </div>
          {freq !== "hourly" ? (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>{t("connect.script.cron.time")}</span>
              <select
                className={styles.cronSelect}
                value={hour}
                onChange={(e) => { const h = Number(e.target.value); setHour(h); emit(undefined, undefined, h); }}
              >
                {Array.from({ length: 24 }, (_, i) => (
                  <option key={i} value={i}>{String(i).padStart(2, "0")}</option>
                ))}
              </select>
              <span>:</span>
              <select
                className={styles.cronSelect}
                value={minute}
                onChange={(e) => { const m = Number(e.target.value); setMinute(m); emit(undefined, m); }}
              >
                {[0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55].map((m) => (
                  <option key={m} value={m}>{String(m).padStart(2, "0")}</option>
                ))}
              </select>
            </div>
          ) : (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>{t("connect.script.cron.minute")}</span>
              <select
                className={styles.cronSelect}
                value={minute}
                onChange={(e) => { const m = Number(e.target.value); setMinute(m); emit(undefined, m); }}
              >
                {[0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55].map((m) => (
                  <option key={m} value={m}>{String(m).padStart(2, "0")}</option>
                ))}
              </select>
            </div>
          )}
          {freq === "weekly" ? (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>{t("connect.script.cron.days")}</span>
              <div className={styles.cronDays}>
                {DAY_KEYS.map((dayKey, i) => {
                  const d = CRON_DAYS[i];
                  const on = days.includes(d);
                  return (
                    <button
                      key={d}
                      type="button"
                      className={styles.cronDay}
                      data-on={on || undefined}
                      onClick={() => {
                        const next = on ? days.filter((x) => x !== d) : [...days, d];
                        setDays(next);
                        emit(undefined, undefined, undefined, next);
                      }}
                    >
                      {t(dayKey as any)}
                    </button>
                  );
                })}
              </div>
            </div>
          ) : null}
          {freq === "monthly" ? (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>{t("connect.script.cron.dayOfMonth")}</span>
              <select
                className={styles.cronSelect}
                value={monthDay}
                onChange={(e) => { const md = Number(e.target.value); setMonthDay(md); emit(undefined, undefined, undefined, undefined, md); }}
              >
                {Array.from({ length: 28 }, (_, i) => (
                  <option key={i + 1} value={i + 1}>{i + 1}.</option>
                ))}
              </select>
            </div>
          ) : null}
          <div className={styles.cronPreview}>
            {value?.expression ?? ""}
          </div>
        </>
      ) : null}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/*  ScriptEditor                                                       */
/* ------------------------------------------------------------------ */

interface ScriptEditorProps {
  script?: ConnectScript;
  hosts: ConnectHost[];
  onClose: () => void;
  onSaved: () => void;
}

function ScriptEditor({ script, hosts, onClose, onSaved }: ScriptEditorProps) {
  const { t } = useI18n();
  const [name, setName] = useState(script?.name ?? "");
  const [description, setDescription] = useState(script?.description ?? "");
  const [content, setContent] = useState(script?.content ?? "#!/bin/bash\n\n");
  const [shell, setShell] = useState<ConnectScriptShell>(script?.shell ?? "bash");
  const [timeout, setTimeout] = useState(script?.timeoutSecs ?? 60);
  const [params, setParams] = useState<ConnectScriptParam[]>(script?.parameters ?? []);
  const [schedule, setSchedule] = useState<ConnectCronSchedule | null>(script?.schedule ?? null);
  const [scheduleHosts, setScheduleHosts] = useState<string[]>(script?.schedule?.targetHosts ?? []);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function save() {
    setSaving(true);
    setError(null);
    const body: ConnectScriptInput = {
      name: name.trim(),
      description: description.trim(),
      content,
      shell,
      timeoutSecs: timeout,
      parameters: params.filter((p) => p.key.trim()),
      schedule: schedule ? { ...schedule, targetHosts: scheduleHosts } : null,
    };
    try {
      if (script) {
        await api.updateConnectScript(script.id, body);
      } else {
        await api.createConnectScript(body);
      }
      onSaved();
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
    } finally {
      setSaving(false);
    }
  }

  function addParam() {
    setParams([...params, { key: "", label: "", defaultValue: "", required: false }]);
  }

  function updateParam(i: number, patch: Partial<ConnectScriptParam>) {
    setParams(params.map((p, j) => (j === i ? { ...p, ...patch } : p)));
  }

  function removeParam(i: number) {
    setParams(params.filter((_, j) => j !== i));
  }

  return (
    <Modal open title={script ? t("connect.script.editTitle") : t("connect.script.newTitle")} onClose={onClose} variant="full">
      <div className={styles.editorForm}>
        <div className={styles.editorFields}>
          <label className={styles.full}>
            {t("connect.script.name")}
            <input value={name} onChange={(e) => setName(e.target.value)} autoFocus />
          </label>
          <label className={styles.full}>
            {t("connect.script.description")}
            <input value={description} onChange={(e) => setDescription(e.target.value)} />
          </label>
          <label>
            {t("connect.script.shell")}
            <select value={shell} onChange={(e) => setShell(e.target.value as ConnectScriptShell)}>
              <option value="bash">Bash</option>
              <option value="sh">sh</option>
            </select>
          </label>
          <label>
            {t("connect.script.timeout")}
            <input type="number" min={1} max={3600} value={timeout} onChange={(e) => setTimeout(Number(e.target.value))} />
          </label>
        </div>
        <div className={styles.codeWrap}>
          <span style={{ color: "var(--text-muted)", fontSize: "0.867rem", fontWeight: 600 }}>{t("connect.script.script")}</span>
          <ShellEditor value={content} onChange={setContent} />
        </div>

        <div className={styles.full}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 8 }}>
            <b>{t("connect.script.parameters")}</b>
            <button type="button" className={styles.iconBtn} onClick={addParam} aria-label={t("connect.script.addParam")}>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M12 5v14M5 12h14" /></svg>
            </button>
          </div>
          <div className={styles.paramList}>
            {params.map((p, i) => (
              <div key={i} className={styles.paramRow}>
                <input placeholder="key" value={p.key} onChange={(e) => updateParam(i, { key: e.target.value })} />
                <input placeholder="Label" value={p.label} onChange={(e) => updateParam(i, { label: e.target.value })} />
                <input placeholder={t("connect.script.paramDefault")} value={p.defaultValue} onChange={(e) => updateParam(i, { defaultValue: e.target.value })} />
                <label style={{ fontSize: "0.8rem" }}>
                  <input type="checkbox" checked={p.required ?? false} onChange={(e) => updateParam(i, { required: e.target.checked })} />
                  {" "}{t("connect.script.paramRequired")}
                </label>
                <button type="button" className={styles.iconBtn} onClick={() => removeParam(i)} aria-label={t("connect.script.removeParam")}>
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M18 6L6 18M6 6l12 12" /></svg>
                </button>
              </div>
            ))}
          </div>
          <p style={{ fontSize: "0.78rem", color: "var(--text-faint)", marginTop: 6 }}>
            Verfuegbar: {"{{hostname}}"}, {"{{ip}}"}, {"{{user}}"}, {"{{port}}"} + eigene
          </p>
        </div>

        <div className={styles.full}>
          <b>{t("connect.script.schedule")}</b>
          <CronBuilder
            value={schedule}
            onChange={(v) => {
              setSchedule(v);
              if (!v) setScheduleHosts([]);
            }}
          />
          {schedule ? (
            <div style={{ marginTop: 10 }}>
              <b style={{ fontSize: "0.85rem" }}>{t("connect.script.targetHosts")}</b>
              <div className={styles.hostPicker}>
                {hosts.map((h) => (
                  <label key={h.id} className={styles.hostPickerItem}>
                    <input
                      type="checkbox"
                      checked={scheduleHosts.includes(h.id)}
                      onChange={(e) => {
                        setScheduleHosts(
                          e.target.checked
                            ? [...scheduleHosts, h.id]
                            : scheduleHosts.filter((x) => x !== h.id),
                        );
                      }}
                    />
                    <span className={styles.hostPickerName}>{h.name}</span>
                    <span className={styles.hostPickerAddr}>{h.address}</span>
                  </label>
                ))}
              </div>
            </div>
          ) : null}
        </div>

        {error ? <p style={{ color: "var(--danger)", gridColumn: "1/-1" }}>{error}</p> : null}

        <div className={styles.full} style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 8 }}>
          <button type="button" className={styles.iconBtn} style={{ width: "auto", height: "auto", padding: "8px 20px", borderRadius: "var(--radius-pill)" }} onClick={onClose}>
            {t("connect.cancel")}
          </button>
          <button
            type="button"
            className={styles.iconBtn}
            style={{ width: "auto", height: "auto", padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "var(--signal)", color: "#fff" }}
            onClick={() => void save()}
            disabled={saving || !name.trim() || !content.trim()}
          >
            {saving ? t("connect.script.saving") : t("connect.script.save")}
          </button>
        </div>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ */
/*  ScriptRunPanel (live streaming terminal)                           */
/* ------------------------------------------------------------------ */

interface HostStreamState {
  hostId: string;
  hostname: string;
  status: ConnectRunStatus;
  exitCode: number | null;
  stdout: string;
  stderr: string;
  durationMs: number;
}

interface ScriptRunPanelProps {
  scriptName: string;
  hostStates: Map<string, HostStreamState>;
  finished: boolean;
  onClose: () => void;
}

export function ScriptRunPanel({ scriptName, hostStates, finished, onClose }: ScriptRunPanelProps) {
  const { t } = useI18n();
  const hosts = Array.from(hostStates.values());
  const [selectedId, setSelectedId] = useState<string | null>(hosts[0]?.hostId ?? null);
  const [tab, setTab] = useState<"stdout" | "stderr">("stdout");
  const outputRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    if (!selectedId && hosts.length > 0) setSelectedId(hosts[0].hostId);
  }, [hosts.length, selectedId]);

  useEffect(() => {
    if (outputRef.current) {
      outputRef.current.scrollTop = outputRef.current.scrollHeight;
    }
  });

  const selected = selectedId ? hostStates.get(selectedId) : undefined;
  const ok = hosts.filter((r) => r.status === "success").length;
  const err = hosts.filter((r) => r.status === "error" || r.status === "unreachable").length;
  const running = hosts.filter((r) => r.status === "running").length;

  return (
    <div>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 12 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <b style={{ fontSize: "1.1rem" }}>{scriptName}</b>
          {!finished ? (
            <span className={styles.liveTag}>LIVE</span>
          ) : null}
        </div>
        <button type="button" className={styles.iconBtn} onClick={onClose} aria-label={t("connect.script.close")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M18 6L6 18M6 6l12 12" /></svg>
        </button>
      </div>
      <div className={styles.runSummary}>
        <div><b>{ok}</b> OK</div>
        {err > 0 ? <div style={{ color: "var(--danger)" }}><b>{err}</b> {t("connect.script.run.error")}</div> : null}
        {running > 0 ? <div style={{ color: "var(--warn)" }}><b>{running}</b> {t("connect.script.run.running")}</div> : null}
      </div>
      <div className={styles.runPanel}>
        <div className={styles.runLeft}>
          <div className={styles.runHead}>
            <span>{t("connect.script.run.host")}</span>
            <span>{t("connect.script.run.status")}</span>
            <span>{t("connect.script.run.duration")}</span>
          </div>
          {hosts.map((r) => (
            <div
              key={r.hostId}
              className={styles.runRow}
              role="button"
              tabIndex={0}
              data-on={r.hostId === selectedId || undefined}
              onClick={() => { setSelectedId(r.hostId); setTab("stdout"); }}
              onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setSelectedId(r.hostId); setTab("stdout"); } }}
            >
              <div>
                <div className={styles.runHostName}>{r.hostname}</div>
              </div>
              <div>
                <span className={styles.runDot} data-status={r.status} />
                {r.status === "running" ? (
                  <span className={styles.runningPulse}>{t("connect.script.run.running")}</span>
                ) : r.status === "success" ? "OK" : r.status === "error" ? `Exit ${r.exitCode}` : r.status}
              </div>
              <div className={styles.runDur}>
                {r.durationMs > 0 ? `${(r.durationMs / 1000).toFixed(1)}s` : ""}
              </div>
            </div>
          ))}
        </div>
        <div className={styles.runRight}>
          {selected ? (
            <>
              <div className={styles.runDetailHead}>
                <span className={styles.runDetailHost}>{selected.hostname}</span>
                <span className={styles.runDetailBadge} data-status={selected.status}>
                  {selected.status === "running" ? `${t("connect.script.run.running")}...` : selected.status === "success" ? "OK" : selected.status === "error" ? `Exit ${selected.exitCode}` : selected.status}
                </span>
              </div>
              <div className={styles.runTabs}>
                <button type="button" className={styles.runTab} data-on={tab === "stdout" || undefined} onClick={() => setTab("stdout")}>
                  stdout
                </button>
                <button type="button" className={styles.runTab} data-on={tab === "stderr" || undefined} onClick={() => setTab("stderr")}>
                  stderr
                </button>
              </div>
              <pre ref={outputRef} className={`${styles.runOutput} ${tab === "stderr" ? styles.runOutputErr : ""}`}>
                {tab === "stdout" ? (selected.stdout || (selected.status === "running" ? "" : t("connect.script.run.empty"))) : (selected.stderr || (selected.status === "running" ? "" : t("connect.script.run.empty")))}
                {selected.status === "running" ? <span className={styles.cursor}>_</span> : null}
              </pre>
            </>
          ) : (
            <div className={styles.runEmpty}>{t("connect.script.run.pickHost")}</div>
          )}
        </div>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ */
/*  HostRunDialog                                                      */
/* ------------------------------------------------------------------ */

interface HostRunDialogProps {
  script: ConnectScript;
  hosts: ConnectHost[];
  /** Hosts already ticked when the dialog opens. */
  preselect?: string[];
  onClose: () => void;
  onRun: (hostIds: string[], params: Record<string, string>) => void;
}

export function HostRunDialog({ script, hosts, preselect, onClose, onRun }: HostRunDialogProps) {
  const { t } = useI18n();
  const [selected, setSelected] = useState<string[]>(preselect ?? []);
  const [paramValues, setParamValues] = useState<Record<string, string>>(() => {
    const out: Record<string, string> = {};
    for (const p of script.parameters ?? []) out[p.key] = p.defaultValue ?? "";
    return out;
  });

  const allSelected = hosts.length > 0 && selected.length === hosts.length;

  return (
    <Modal open title={t("connect.script.runTitle", { name: script.name })} onClose={onClose}>
      <div>
        <div style={{ marginBottom: 12 }}>
          <label style={{ fontSize: "0.85rem", fontWeight: 600 }}>
            <input
              type="checkbox"
              checked={allSelected}
              onChange={() => setSelected(allSelected ? [] : hosts.map((h) => h.id))}
            />
            {" "}{t("connect.script.allHosts")}
          </label>
        </div>
        <div className={styles.hostPicker}>
          {hosts.map((h) => (
            <label key={h.id} className={styles.hostPickerItem}>
              <input
                type="checkbox"
                checked={selected.includes(h.id)}
                onChange={(e) =>
                  setSelected(e.target.checked ? [...selected, h.id] : selected.filter((x) => x !== h.id))
                }
              />
              <span className={styles.hostPickerName}>{h.name}</span>
              <span className={styles.hostPickerAddr}>{h.address}</span>
            </label>
          ))}
        </div>
        {(script.parameters?.length ?? 0) > 0 ? (
          <div style={{ marginTop: 16 }}>
            <b style={{ fontSize: "0.85rem" }}>Parameter</b>
            {(script.parameters ?? []).map((p) => (
              <label key={p.key} style={{ display: "block", marginTop: 8, fontSize: "0.85rem" }}>
                {p.label || p.key} {p.required ? "*" : ""}
                <input
                  value={paramValues[p.key] ?? ""}
                  onChange={(e) => setParamValues({ ...paramValues, [p.key]: e.target.value })}
                  placeholder={p.defaultValue}
                  style={{ display: "block", width: "100%", marginTop: 4 }}
                />
              </label>
            ))}
          </div>
        ) : null}
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 16 }}>
          <button type="button" onClick={onClose} style={{ padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "transparent", border: "1px solid var(--line-strong)", color: "var(--text)", cursor: "pointer" }}>
            {t("connect.cancel")}
          </button>
          <button
            type="button"
            disabled={selected.length === 0}
            onClick={() => onRun(selected, paramValues)}
            style={{ padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "var(--signal)", color: "#fff", border: 0, cursor: "pointer", opacity: selected.length === 0 ? 0.5 : 1 }}
          >
            {t("connect.script.execute", { count: selected.length })}
          </button>
        </div>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ */
/*  ConnectScripts (Hauptkomponente)                                   */
/* ------------------------------------------------------------------ */

interface CronSchedule {
  expression: string;
  enabled: boolean;
  targetHosts: string[];
}

export interface ConnectScriptsProps {
  hosts: ConnectHost[];
  isAdmin: boolean;
}

export function ConnectScripts({ hosts, isAdmin }: ConnectScriptsProps) {
  const { t } = useI18n();
  const [scripts, setScripts] = useState<ConnectScript[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [editor, setEditor] = useState<ConnectScript | "new" | null>(null);
  const [runDialog, setRunDialog] = useState<ConnectScript | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const [streamStates, setStreamStates] = useState<Map<string, HostStreamState>>(new Map());
  const [streamScript, setStreamScript] = useState<string | null>(null);
  const [streamFinished, setStreamFinished] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  const reload = useCallback(async () => {
    try {
      const res = await api.listConnectScripts();
      setScripts(res.scripts);
      setError(null);
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  async function handleDelete(id: string) {
    setConfirmDeleteId(null);
    setDeleting(id);
    try {
      await api.deleteConnectScript(id);
      await reload();
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
    } finally {
      setDeleting(null);
    }
  }

  function handleRun(script: ConnectScript, hostIds: string[], params: Record<string, string>) {
    setRunDialog(null);
    setStreamFinished(false);
    setStreamScript(script.name);

    const initial = new Map<string, HostStreamState>();
    for (const hid of hostIds) {
      const host = hosts.find((h) => h.id === hid);
      initial.set(hid, {
        hostId: hid,
        hostname: host?.name ?? hid,
        status: "running",
        exitCode: null,
        stdout: "",
        stderr: "",
        durationMs: 0,
      });
    }
    setStreamStates(initial);

    const ctrl = new AbortController();
    abortRef.current = ctrl;

    api.runConnectScriptStream(
      script.id,
      { hosts: hostIds, parameters: params },
      (event: ConnectStreamEvent) => {
        setStreamStates((prev) => {
          const next = new Map(prev);
          const cur = next.get(event.hostId);
          if (!cur) return prev;
          if (event.type === "output") {
            const field = event.stream === "stderr" ? "stderr" : "stdout";
            next.set(event.hostId, { ...cur, [field]: cur[field] + event.data });
          } else if (event.type === "done") {
            next.set(event.hostId, {
              ...cur,
              status: event.status,
              exitCode: event.exitCode,
              durationMs: event.durationMs,
            });
          }
          return next;
        });
      },
      ctrl.signal,
    ).then(() => setStreamFinished(true))
     .catch(() => setStreamFinished(true));
  }

  if (!isAdmin) return null;

  return (
    <div className={styles.scripts}>
      <div className={styles.head}>
        <h2 className={styles.headTitle}>Scripts</h2>
        <div className={styles.headActions}>
          <button
            type="button"
            onClick={() => setEditor("new")}
            style={{ padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "var(--signal)", color: "#fff", border: 0, fontWeight: 600, cursor: "pointer" }}
          >
            + {t("connect.script.new")}
          </button>
        </div>
      </div>

      {error ? <p style={{ color: "var(--danger)" }}>{error}</p> : null}

      {!loading && scripts.length === 0 ? (
        <div className={styles.empty}>
          <p className={styles.emptyTitle}>{t("connect.script.empty")}</p>
          <p>{t("connect.script.emptyHint")}</p>
        </div>
      ) : null}

      <div className={styles.list}>
        {scripts.map((s) => (
          <div key={s.id} className={styles.item} role="button" tabIndex={0} onClick={() => setRunDialog(s)} onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setRunDialog(s); } }}>
            <div className={styles.itemIcon}>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                <polyline points="4 17 10 11 4 5" />
                <line x1="12" y1="19" x2="20" y2="19" />
              </svg>
            </div>
            <div className={styles.itemBody}>
              <div className={styles.itemName}>{s.name}</div>
              {s.description ? <div className={styles.itemDesc}>{s.description}</div> : null}
            </div>
            <div className={styles.itemMeta}>
              {s.schedule ? <span className={`${styles.badge} ${styles.badgeCron}`}>{t("connect.script.schedule")}</span> : null}
              {(s.parameters?.length ?? 0) > 0 ? (
                <span className={`${styles.badge} ${styles.badgeParams}`}>{s.parameters.length} {t("connect.script.paramShort")}</span>
              ) : null}
            </div>
            <div className={styles.itemActions} onClick={(e) => e.stopPropagation()}>
              <button
                type="button"
                className={styles.iconBtn}
                onClick={() => setEditor(s)}
                aria-label={t("connect.menu.edit")}
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                  <path d="M4 20h4L19 9l-4-4L4 16v4z" />
                </svg>
              </button>
              <button
                type="button"
                className={styles.iconBtn}
                onClick={() => setConfirmDeleteId(s.id)}
                disabled={deleting === s.id}
                aria-label={t("connect.script.delete")}
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                  <polyline points="3 6 5 6 21 6" />
                  <path d="M19 6l-2 14H7L5 6" />
                  <path d="M10 11v6" />
                  <path d="M14 11v6" />
                </svg>
              </button>
            </div>
          </div>
        ))}
      </div>

      {streamScript ? (
        <ScriptRunPanel
          scriptName={streamScript}
          hostStates={streamStates}
          finished={streamFinished}
          onClose={() => {
            if (abortRef.current) abortRef.current.abort();
            setStreamScript(null);
            setStreamStates(new Map());
          }}
        />
      ) : null}

      {editor ? (
        <ScriptEditor
          script={editor === "new" ? undefined : editor}
          hosts={hosts}
          onClose={() => setEditor(null)}
          onSaved={() => { setEditor(null); void reload(); }}
        />
      ) : null}

      {runDialog ? (
        <HostRunDialog
          script={runDialog}
          hosts={hosts}
          onClose={() => setRunDialog(null)}
          onRun={(hostIds, params) => void handleRun(runDialog, hostIds, params)}
        />
      ) : null}

      {confirmDeleteId ? (() => {
        const s = scripts.find((x) => x.id === confirmDeleteId);
        return s ? (
          <ConfirmDialog
            title={t("connect.script.deleteTitle")}
            body={t("connect.script.deleteBody", { name: s.name })}
            confirmLabel={t("connect.script.delete")}
            cancelLabel={t("connect.cancel")}
            busy={deleting === confirmDeleteId}
            onConfirm={() => void handleDelete(confirmDeleteId)}
            onCancel={() => setConfirmDeleteId(null)}
          />
        ) : null;
      })() : null}
    </div>
  );
}
