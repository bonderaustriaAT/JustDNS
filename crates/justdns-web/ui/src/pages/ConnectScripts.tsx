// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";

import { Modal } from "../components/Modal";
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
  type ConnectScriptRun,
} from "../lib/api";
import styles from "./ConnectScripts.module.css";

/* ------------------------------------------------------------------ */
/*  CronBuilder                                                        */
/* ------------------------------------------------------------------ */

type CronFrequency = "daily" | "weekly" | "monthly" | "hourly";

const DAYS = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"] as const;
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
          {" "}Zeitplan aktiv
        </label>
      </div>
      {enabled ? (
        <>
          <div className={styles.cronRow}>
            <span className={styles.cronLabel}>Frequenz</span>
            <select
              className={styles.cronSelect}
              value={freq}
              onChange={(e) => { const f = e.target.value as CronFrequency; setFreq(f); emit(f); }}
            >
              <option value="hourly">Stuendlich</option>
              <option value="daily">Taeglich</option>
              <option value="weekly">Woechentlich</option>
              <option value="monthly">Monatlich</option>
            </select>
          </div>
          {freq !== "hourly" ? (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>Uhrzeit</span>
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
              <span className={styles.cronLabel}>Minute</span>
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
              <span className={styles.cronLabel}>Tage</span>
              <div className={styles.cronDays}>
                {DAYS.map((label, i) => {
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
                      {label}
                    </button>
                  );
                })}
              </div>
            </div>
          ) : null}
          {freq === "monthly" ? (
            <div className={styles.cronRow}>
              <span className={styles.cronLabel}>Tag</span>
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
    <Modal open title={script ? "Script bearbeiten" : "Neues Script"} onClose={onClose} variant="full">
      <div className={styles.editorForm}>
        <div className={styles.editorFields}>
          <label className={styles.full}>
            Name
            <input value={name} onChange={(e) => setName(e.target.value)} autoFocus />
          </label>
          <label className={styles.full}>
            Beschreibung
            <input value={description} onChange={(e) => setDescription(e.target.value)} />
          </label>
          <label>
            Shell
            <select value={shell} onChange={(e) => setShell(e.target.value as ConnectScriptShell)}>
              <option value="bash">Bash</option>
              <option value="sh">sh</option>
            </select>
          </label>
          <label>
            Timeout (Sek.)
            <input type="number" min={1} max={3600} value={timeout} onChange={(e) => setTimeout(Number(e.target.value))} />
          </label>
        </div>
        <label className={styles.codeWrap}>
          Script
          <textarea
            className={styles.codeArea}
            value={content}
            onChange={(e) => setContent(e.target.value)}
            spellCheck={false}
          />
        </label>

        <div className={styles.full}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: 8 }}>
            <b>Parameter</b>
            <button type="button" className={styles.iconBtn} onClick={addParam} aria-label="Parameter hinzufuegen">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M12 5v14M5 12h14" /></svg>
            </button>
          </div>
          <div className={styles.paramList}>
            {params.map((p, i) => (
              <div key={i} className={styles.paramRow}>
                <input placeholder="key" value={p.key} onChange={(e) => updateParam(i, { key: e.target.value })} />
                <input placeholder="Label" value={p.label} onChange={(e) => updateParam(i, { label: e.target.value })} />
                <input placeholder="Standard" value={p.defaultValue} onChange={(e) => updateParam(i, { defaultValue: e.target.value })} />
                <label style={{ fontSize: "0.8rem" }}>
                  <input type="checkbox" checked={p.required ?? false} onChange={(e) => updateParam(i, { required: e.target.checked })} />
                  {" "}Pflicht
                </label>
                <button type="button" className={styles.iconBtn} onClick={() => removeParam(i)} aria-label="Entfernen">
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
          <b>Zeitplan</b>
          <CronBuilder
            value={schedule}
            onChange={(v) => {
              setSchedule(v);
              if (!v) setScheduleHosts([]);
            }}
          />
          {schedule ? (
            <div style={{ marginTop: 10 }}>
              <b style={{ fontSize: "0.85rem" }}>Ziel-Hosts</b>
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
            Abbrechen
          </button>
          <button
            type="button"
            className={styles.iconBtn}
            style={{ width: "auto", height: "auto", padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "var(--signal)", color: "#fff" }}
            onClick={() => void save()}
            disabled={saving || !name.trim() || !content.trim()}
          >
            {saving ? "Speichern..." : "Speichern"}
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
        <button type="button" className={styles.iconBtn} onClick={onClose} aria-label="Schliessen">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><path d="M18 6L6 18M6 6l12 12" /></svg>
        </button>
      </div>
      <div className={styles.runSummary}>
        <div><b>{ok}</b> OK</div>
        {err > 0 ? <div style={{ color: "var(--danger)" }}><b>{err}</b> Fehler</div> : null}
        {running > 0 ? <div style={{ color: "var(--warn)" }}><b>{running}</b> Laeuft</div> : null}
      </div>
      <div className={styles.runPanel}>
        <div className={styles.runLeft}>
          <div className={styles.runHead}>
            <span>Host</span>
            <span>Status</span>
            <span>Dauer</span>
          </div>
          {hosts.map((r) => (
            <div
              key={r.hostId}
              className={styles.runRow}
              data-on={r.hostId === selectedId || undefined}
              onClick={() => { setSelectedId(r.hostId); setTab("stdout"); }}
            >
              <div>
                <div className={styles.runHostName}>{r.hostname}</div>
              </div>
              <div>
                <span className={styles.runDot} data-status={r.status} />
                {r.status === "running" ? (
                  <span className={styles.runningPulse}>Laeuft</span>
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
                  {selected.status === "running" ? "Laeuft..." : selected.status === "success" ? "OK" : selected.status === "error" ? `Exit ${selected.exitCode}` : selected.status}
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
                {tab === "stdout" ? (selected.stdout || (selected.status === "running" ? "" : "(leer)")) : (selected.stderr || (selected.status === "running" ? "" : "(leer)"))}
                {selected.status === "running" ? <span className={styles.cursor}>_</span> : null}
              </pre>
            </>
          ) : (
            <div className={styles.runEmpty}>Host auswaehlen</div>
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
  const [selected, setSelected] = useState<string[]>(preselect ?? []);
  const [paramValues, setParamValues] = useState<Record<string, string>>(() => {
    const out: Record<string, string> = {};
    for (const p of script.parameters ?? []) out[p.key] = p.defaultValue ?? "";
    return out;
  });

  const allSelected = hosts.length > 0 && selected.length === hosts.length;

  return (
    <Modal open title={`"${script.name}" ausfuehren`} onClose={onClose}>
      <div>
        <div style={{ marginBottom: 12 }}>
          <label style={{ fontSize: "0.85rem", fontWeight: 600 }}>
            <input
              type="checkbox"
              checked={allSelected}
              onChange={() => setSelected(allSelected ? [] : hosts.map((h) => h.id))}
            />
            {" "}Alle Hosts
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
            Abbrechen
          </button>
          <button
            type="button"
            disabled={selected.length === 0}
            onClick={() => onRun(selected, paramValues)}
            style={{ padding: "8px 20px", borderRadius: "var(--radius-pill)", background: "var(--signal)", color: "#fff", border: 0, cursor: "pointer", opacity: selected.length === 0 ? 0.5 : 1 }}
          >
            Ausfuehren ({selected.length})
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

/* ------------------------------------------------------------------ */
/*  ScriptHistory                                                      */
/* ------------------------------------------------------------------ */

function statusBadge(status: string) {
  const colors: Record<string, string> = {
    success: "var(--ok, #2a7)",
    error: "var(--danger, #d33)",
    timeout: "var(--warn, #e90)",
    unreachable: "var(--muted, #888)",
  };
  return (
    <span
      style={{
        display: "inline-block",
        padding: "2px 8px",
        borderRadius: 9999,
        fontSize: "0.75rem",
        fontWeight: 600,
        background: `color-mix(in srgb, ${colors[status] ?? "#888"} 18%, transparent)`,
        color: colors[status] ?? "#888",
      }}
    >
      {status}
    </span>
  );
}

function ScriptHistory({ scriptId }: { scriptId: string }) {
  const [runs, setRuns] = useState<ConnectScriptRun[]>([]);
  const [loading, setLoading] = useState(true);
  const [expanded, setExpanded] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    api.getConnectScriptRuns(scriptId).then((r) => {
      if (!cancelled) { setRuns(r); setLoading(false); }
    }).catch(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [scriptId]);

  if (loading) return <div style={{ padding: "8px 0", opacity: 0.6 }}>Laden...</div>;
  if (runs.length === 0) return <div style={{ padding: "8px 0", opacity: 0.6 }}>Kein Verlauf</div>;

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
      {runs.map((run) => {
        const allOk = run.results.every((r) => r.status === "success");
        const isOpen = expanded === run.runId;
        return (
          <div key={run.runId}>
            <div
              onClick={() => setExpanded(isOpen ? null : run.runId)}
              style={{
                display: "flex",
                alignItems: "center",
                gap: 10,
                padding: "6px 8px",
                borderRadius: 6,
                cursor: "pointer",
                background: isOpen ? "var(--bg-hover, rgba(128,128,128,0.08))" : "transparent",
              }}
            >
              <span style={{ fontSize: "0.8rem", opacity: 0.65, minWidth: 130 }}>
                {new Date(run.startedAt).toLocaleString()}
              </span>
              {statusBadge(allOk ? "success" : "error")}
              {run.trigger === "scheduled" ? (
                <span style={{ fontSize: "0.7rem", opacity: 0.5, fontStyle: "italic" }}>Zeitplan</span>
              ) : null}
              <span style={{ fontSize: "0.75rem", opacity: 0.5, marginLeft: "auto" }}>
                {run.results.length} Host{run.results.length !== 1 ? "s" : ""}
              </span>
            </div>
            {isOpen ? (
              <div style={{ marginLeft: 16, marginTop: 4, display: "flex", flexDirection: "column", gap: 6 }}>
                {run.results.map((r) => (
                  <div
                    key={r.hostId}
                    style={{
                      padding: "6px 10px",
                      borderRadius: 6,
                      background: "var(--bg-hover, rgba(128,128,128,0.06))",
                      fontSize: "0.85rem",
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <strong>{r.hostname}</strong>
                      {statusBadge(r.status)}
                      <span style={{ opacity: 0.5 }}>
                        {r.exitCode != null ? `Exit ${r.exitCode}` : ""} &middot; {r.durationMs}ms
                      </span>
                    </div>
                    {r.stdoutExcerpt ? (
                      <pre style={{ margin: "4px 0 0", whiteSpace: "pre-wrap", fontSize: "0.78rem", opacity: 0.8, maxHeight: 120, overflow: "auto" }}>
                        {r.stdoutExcerpt}
                      </pre>
                    ) : null}
                    {r.stderrExcerpt ? (
                      <pre style={{ margin: "2px 0 0", whiteSpace: "pre-wrap", fontSize: "0.78rem", color: "var(--danger, #d33)", maxHeight: 80, overflow: "auto" }}>
                        {r.stderrExcerpt}
                      </pre>
                    ) : null}
                  </div>
                ))}
              </div>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

export interface ConnectScriptsProps {
  hosts: ConnectHost[];
  isAdmin: boolean;
}

export function ConnectScripts({ hosts, isAdmin }: ConnectScriptsProps) {
  const [scripts, setScripts] = useState<ConnectScript[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [editor, setEditor] = useState<ConnectScript | "new" | null>(null);
  const [runDialog, setRunDialog] = useState<ConnectScript | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);

  const [historyId, setHistoryId] = useState<string | null>(null);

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
            + Neues Script
          </button>
        </div>
      </div>

      {error ? <p style={{ color: "var(--danger)" }}>{error}</p> : null}

      {!loading && scripts.length === 0 ? (
        <div className={styles.empty}>
          <p className={styles.emptyTitle}>Noch keine Scripts</p>
          <p>Scripts erstellen, um Befehle auf mehreren Servern gleichzeitig auszufuehren.</p>
        </div>
      ) : null}

      <div className={styles.list}>
        {scripts.map((s) => (
          <div key={s.id}>
            <div className={styles.item} onClick={() => setRunDialog(s)}>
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
                {s.schedule ? <span className={`${styles.badge} ${styles.badgeCron}`}>Zeitplan</span> : null}
                {(s.parameters?.length ?? 0) > 0 ? (
                  <span className={`${styles.badge} ${styles.badgeParams}`}>{s.parameters.length} Param.</span>
                ) : null}
              </div>
              <div className={styles.itemActions} onClick={(e) => e.stopPropagation()}>
                <button
                  type="button"
                  className={styles.iconBtn}
                  onClick={() => setHistoryId(historyId === s.id ? null : s.id)}
                  aria-label="Verlauf"
                  title="Verlauf"
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                    <circle cx="12" cy="12" r="10" />
                    <polyline points="12 6 12 12 16 14" />
                  </svg>
                </button>
                <button
                  type="button"
                  className={styles.iconBtn}
                  onClick={() => setEditor(s)}
                  aria-label="Bearbeiten"
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
                    <path d="M4 20h4L19 9l-4-4L4 16v4z" />
                  </svg>
                </button>
                <button
                  type="button"
                  className={styles.iconBtn}
                  onClick={() => void handleDelete(s.id)}
                  disabled={deleting === s.id}
                  aria-label="Loeschen"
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
            {historyId === s.id ? (
              <div style={{ padding: "8px 12px 12px 48px" }}>
                <h4 style={{ margin: "0 0 6px", fontSize: "0.85rem", opacity: 0.7 }}>Verlauf</h4>
                <ScriptHistory scriptId={s.id} />
              </div>
            ) : null}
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
    </div>
  );
}
