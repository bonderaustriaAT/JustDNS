// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

// Uebernahme aus Pi-hole und AdGuard Home: Quelle, Vorschau, Fertig.
// Dieselben drei Schritte tragen den Setup-Assistenten und die Einstellungsseite,
// darum liegen Zustand und Darstellung hier und nicht in einer der beiden Seiten.

import { useCallback, useMemo, useState } from "react";

import {
  ApiError,
  api,
  apiErrorText,
  type ImportArea,
  type ImportAreaReport,
  type ImportReport,
  type ImportRequest,
  type ImportSelection,
  type ImportSourceInfo,
  type ImportSourceKind,
} from "../lib/api";
import { bytesToBase64 } from "../lib/backupFile";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { saveBlob } from "../lib/saveBlob";
import styles from "./ImportFlow.module.css";

/** Die drei Schritte der Uebernahme. */
export type ImportStage = "source" | "preview" | "done";

/** Woher gelesen wird. */
export type ImportWay = "live" | "file";

/** Reihenfolge der Bereiche in Vorschau und Ergebnis. */
const AREAS: ImportArea[] = ["subscriptions", "block", "allow", "devices"];

/** Auswahl der Quellart im Schritt Quelle; `auto` laesst den Server erkennen. */
const KINDS: (ImportSourceKind | "auto")[] = ["auto", "piHole6", "adGuardHome"];

const ALL: ImportSelection = { subscriptions: true, block: true, allow: true, devices: true };

/** Hoechstgroesse einer hochgeladenen Datei, wie im Server. */
const MAX_UPLOAD = 64 * 1024 * 1024;

/** Text zu einem Schluessel, mit Rueckfall wenn die Oberflaeche ihn nicht kennt
 *  (ein neuerer Server kann einen Grund melden, den dieses Bundle noch nicht hat). */
function textFor(t: (key: MessageKey) => string, key: string, fallback: string): string {
  const text = t(key as MessageKey);
  return text === key ? fallback : text;
}

/** Alles, was die drei Schritte brauchen. */
export interface ImportFlowState {
  stage: ImportStage;
  way: ImportWay;
  setWay: (way: ImportWay) => void;
  kind: ImportSourceKind | "auto";
  setKind: (kind: ImportSourceKind | "auto") => void;
  url: string;
  setUrl: (url: string) => void;
  username: string;
  setUsername: (name: string) => void;
  password: string;
  setPassword: (password: string) => void;
  file: File | null;
  setFile: (file: File | null) => void;
  selected: ImportSelection;
  toggleArea: (area: ImportArea) => void;
  info: ImportSourceInfo | null;
  report: ImportReport | null;
  error: string | null;
  busy: boolean;
  /** Quelle pruefen, Art und Version anzeigen. */
  probe: () => Promise<boolean>;
  /** Vorschau lesen; bei Erfolg steht der Schritt auf `preview`. */
  analyze: () => Promise<boolean>;
  /** Ausgewaehltes ergaenzen; bei Erfolg steht der Schritt auf `done`. */
  apply: () => Promise<boolean>;
  /** Zurueck auf den Schritt Quelle, Zugangsdaten bleiben wie eingegeben. */
  back: () => void;
  /** Von vorn, auch die Eingaben raeumen. */
  reset: () => void;
  /** Ob die Quelle vollstaendig genug fuer einen Lauf ist. */
  ready: boolean;
}

/** Zustand der Uebernahme. Zugangsdaten bleiben in diesem Zustand, sie gehen
 *  nur im Anfragekoerper mit und werden nirgends abgelegt. */
export function useImportFlow(): ImportFlowState {
  const { t } = useI18n();
  const [stage, setStage] = useState<ImportStage>("source");
  const [way, setWayRaw] = useState<ImportWay>("live");
  const [kind, setKind] = useState<ImportSourceKind | "auto">("auto");
  const [url, setUrl] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const [selected, setSelected] = useState<ImportSelection>(ALL);
  const [info, setInfo] = useState<ImportSourceInfo | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const setWay = useCallback((next: ImportWay) => {
    setWayRaw(next);
    setInfo(null);
    setError(null);
  }, []);

  const ready = way === "live" ? url.trim() !== "" : file !== null;

  /** Anfragekoerper bauen; die Datei wird erst hier gelesen. */
  const body = useCallback(
    async (withSelection: boolean): Promise<ImportRequest> => {
      const request: ImportRequest = {};
      if (withSelection) request.selected = selected;
      if (way === "file") {
        if (!file) throw new Error("no file");
        if (file.size > MAX_UPLOAD) throw new ApiError(413, t("import.fileTooLarge"));
        request.file = bytesToBase64(new Uint8Array(await file.arrayBuffer()));
        request.fileName = file.name;
        return request;
      }
      request.url = url.trim();
      if (kind !== "auto") request.kind = kind;
      if (username.trim() !== "") request.username = username.trim();
      if (password !== "") request.password = password;
      return request;
    },
    [file, kind, password, selected, t, url, username, way],
  );

  /** Fehler der Quelle in einen Satz uebersetzen; der Serverhinweis haengt an. */
  const explain = useCallback(
    (cause: unknown): string => {
      if (cause instanceof ApiError) {
        const detail = apiErrorText(cause);
        if (cause.status === 401) return t("import.err.credentials");
        if (cause.status === 413) return detail || t("import.fileTooLarge");
        if (cause.status === 502) return detail || t("import.err.unreachable");
        if (cause.status === 400) return detail || t("import.err.badSource");
        return detail || t("import.err.failed");
      }
      return t("import.err.failed");
    },
    [t],
  );

  const run = useCallback(
    async <T,>(call: (request: ImportRequest) => Promise<T>, withSelection: boolean): Promise<T | null> => {
      setBusy(true);
      setError(null);
      try {
        return await call(await body(withSelection));
      } catch (cause) {
        setError(explain(cause));
        return null;
      } finally {
        setBusy(false);
      }
    },
    [body, explain],
  );

  const probe = useCallback(async () => {
    const found = await run((request) => api.importProbe(request), false);
    if (found) setInfo(found);
    return found !== null;
  }, [run]);

  const analyze = useCallback(async () => {
    const next = await run((request) => api.importAnalyze(request), true);
    if (next) {
      setReport(next);
      setInfo(next.source);
      setStage("preview");
    }
    return next !== null;
  }, [run]);

  const apply = useCallback(async () => {
    const next = await run((request) => api.importApply(request), true);
    if (next) {
      setReport(next);
      setInfo(next.source);
      setStage("done");
    }
    return next !== null;
  }, [run]);

  const toggleArea = useCallback((area: ImportArea) => {
    setSelected((current) => ({ ...current, [area]: !current[area] }));
  }, []);

  const back = useCallback(() => {
    setStage("source");
    setError(null);
  }, []);

  const reset = useCallback(() => {
    setStage("source");
    setWayRaw("live");
    setKind("auto");
    setUrl("");
    setUsername("");
    setPassword("");
    setFile(null);
    setSelected(ALL);
    setInfo(null);
    setReport(null);
    setError(null);
  }, []);

  return {
    stage,
    way,
    setWay,
    kind,
    setKind,
    url,
    setUrl,
    username,
    setUsername,
    password,
    setPassword,
    file,
    setFile,
    selected,
    toggleArea,
    info,
    report,
    error,
    busy,
    probe,
    analyze,
    apply,
    back,
    reset,
    ready,
  };
}

/** Der Hinweis, der auf jedem Schritt steht: keine Konten, keine Passwoerter,
 *  Zugangsdaten nur fuer diesen Lauf. */
export function ImportSafetyNote() {
  const { t } = useI18n();
  return (
    <p className={styles.safety} role="note">
      <span className={styles.safetyMark} aria-hidden="true">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
          <path d="M12 3l7 3v6c0 4.2-2.9 7.6-7 9-4.1-1.4-7-4.8-7-9V6z" />
          <path d="M9 12l2 2 4-4" />
        </svg>
      </span>
      <span>
        <b>{t("import.safety.title")}</b> {t("import.safety.text")}
      </span>
    </p>
  );
}

/** Schritt 1: Live-Verbindung oder Datei, dazu Art und Version der Quelle. */
export function ImportSourceStep({ flow }: { flow: ImportFlowState }) {
  const { t } = useI18n();
  return (
    <div className={styles.step}>
      <ImportSafetyNote />
      <p className={styles.addOnly} role="note">
        {t("import.addOnly")}
      </p>

      <div className={styles.ways} role="group" aria-label={t("import.wayLabel")}>
        {(["live", "file"] as const).map((option) => (
          <button
            key={option}
            type="button"
            className={styles.way}
            aria-pressed={flow.way === option}
            onClick={() => flow.setWay(option)}
          >
            <span className={styles.wayTitle}>{t(`import.way.${option}` as MessageKey)}</span>
            <span className={styles.wayText}>{t(`import.way.${option}Desc` as MessageKey)}</span>
          </button>
        ))}
      </div>

      {flow.way === "live" ? (
        <>
          <label className={styles.field}>
            <span className={styles.label}>{t("import.kindLabel")}</span>
            <select
              className={styles.select}
              value={flow.kind}
              onChange={(event) => flow.setKind(event.target.value as ImportSourceKind | "auto")}
            >
              {KINDS.map((option) => (
                <option key={option} value={option}>
                  {t(`import.kind.${option}` as MessageKey)}
                </option>
              ))}
            </select>
            <span className={styles.hint}>{t("import.kindHint")}</span>
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("import.urlLabel")}</span>
            <input
              className={styles.input}
              type="text"
              inputMode="url"
              autoComplete="off"
              placeholder="http://192.168.1.2"
              value={flow.url}
              onChange={(event) => flow.setUrl(event.target.value)}
            />
            <span className={styles.hint}>{t("import.urlHint")}</span>
          </label>
          {flow.url.trim().toLowerCase().startsWith("http://") ? (
            <p className={styles.incomplete} role="note">
              {t("import.plainHttp")}
            </p>
          ) : null}
          <label className={styles.field}>
            <span className={styles.label}>{t("import.userLabel")}</span>
            <input
              className={styles.input}
              type="text"
              autoComplete="off"
              value={flow.username}
              onChange={(event) => flow.setUsername(event.target.value)}
            />
            <span className={styles.hint}>{t("import.userHint")}</span>
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("import.passwordLabel")}</span>
            <input
              className={styles.input}
              type="password"
              autoComplete="off"
              value={flow.password}
              onChange={(event) => flow.setPassword(event.target.value)}
            />
            <span className={styles.hint}>{t("import.passwordHint")}</span>
          </label>
        </>
      ) : (
        <label className={styles.field}>
          <span className={styles.label}>{t("import.fileLabel")}</span>
          <input
            className={styles.file}
            type="file"
            accept=".zip,.tar.gz,.tgz,.gz,.db,.yaml,.yml,application/zip,application/gzip,application/octet-stream"
            onChange={(event) => flow.setFile(event.target.files?.[0] ?? null)}
          />
          <span className={styles.hint}>{t("import.fileHint")}</span>
        </label>
      )}

      <div className={styles.probeRow}>
        <button
          type="button"
          className={styles.ghost}
          disabled={flow.busy || !flow.ready}
          onClick={() => void flow.probe()}
        >
          {t("import.probeButton")}
        </button>
        {flow.info ? (
          <span className={styles.found} role="status">
            {t("import.found", {
              kind: t(`import.kind.${flow.info.kind}` as MessageKey),
              version: flow.info.version ?? t("import.versionUnknown"),
            })}
            {flow.info.origin ? ` · ${flow.info.origin}` : ""}
          </span>
        ) : null}
      </div>
    </div>
  );
}

/** Eine Zahlenkachel je Bereich, mit Haken zum Abwaehlen. */
function AreaCard({
  area,
  figures,
  checked,
  phase,
  onToggle,
}: {
  area: ImportArea;
  figures: ImportAreaReport;
  checked: boolean;
  phase: "preview" | "done";
  onToggle?: () => void;
}) {
  const { t } = useI18n();
  const rows: [string, number][] =
    phase === "preview"
      ? [
          [t("import.figure.new"), figures.new],
          [t("import.figure.duplicate"), figures.duplicate],
          [t("import.figure.rejected"), figures.rejected],
        ]
      : [
          [t("import.figure.created"), figures.created],
          [t("import.figure.duplicate"), figures.duplicate],
          ...(figures.disabled > 0
            ? ([[t("import.figure.disabled"), figures.disabled]] as [string, number][])
            : []),
          [t("import.figure.failed"), figures.failed],
        ];
  return (
    <section className={styles.area} data-off={!checked || undefined}>
      <header className={styles.areaHead}>
        {onToggle ? (
          <label className={styles.check}>
            <input type="checkbox" checked={checked} onChange={onToggle} />
            <span>{t(`import.area.${area}` as MessageKey)}</span>
          </label>
        ) : (
          <span className={styles.areaName}>{t(`import.area.${area}` as MessageKey)}</span>
        )}
      </header>
      <dl className={styles.figures}>
        {rows.map(([label, value]) => (
          <div key={label} className={styles.figure}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {figures.samples.length > 0 ? (
        <ul className={styles.samples}>
          {figures.samples.slice(0, 6).map((sample) => (
            <li key={sample} title={sample}>
              {sample}
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}

/** Nicht uebernommene Posten, nach Grund gruppiert. */
function SkippedGroups({ report }: { report: ImportReport }) {
  const { t } = useI18n();
  const groups = useMemo(() => {
    const byReason = new Map<string, { reasonText: string; items: string[]; count: number }>();
    for (const entry of report.skipped) {
      const group = byReason.get(entry.reason) ?? { reasonText: entry.reasonText, items: [], count: 0 };
      group.count += 1;
      if (group.items.length < 8) {
        group.items.push(entry.detail ? `${entry.raw} (${entry.detail})` : entry.raw);
      }
      byReason.set(entry.reason, group);
    }
    return [...byReason.entries()].sort((a, b) => b[1].count - a[1].count);
  }, [report.skipped]);

  if (groups.length === 0 && report.skippedOverLimit === 0) return null;
  return (
    <section className={styles.block}>
      <h3 className={styles.blockTitle}>{t("import.skipped.title")}</h3>
      <p className={styles.blockText}>{t("import.skipped.lede")}</p>
      {report.skippedOverLimit > 0 ? (
        <p className={styles.blockText}>
          {t("import.skipped.overLimit", { count: report.skippedOverLimit })}
        </p>
      ) : null}
      <ul className={styles.groups}>
        {groups.map(([reason, group]) => (
          <li key={reason} className={styles.group}>
            <span className={styles.groupHead}>
              <span className={styles.groupName}>
                {textFor(t, `import.reason.${reason}`, group.reasonText)}
              </span>
              <span className={styles.groupCount}>{group.count}</span>
            </span>
            <ul className={styles.samples}>
              {group.items.map((item, index) => (
                <li key={`${item}-${index}`} title={item}>
                  {item}
                </li>
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Bereiche, die JustDNS nicht uebernimmt: nur gezaehlt und benannt. */
function NoteGroups({ report }: { report: ImportReport }) {
  const { t } = useI18n();
  if (report.notes.length === 0) return null;
  return (
    <section className={styles.block}>
      <h3 className={styles.blockTitle}>{t("import.notes.title")}</h3>
      <p className={styles.blockText}>{t("import.notes.lede")}</p>
      <ul className={styles.groups}>
        {report.notes.map((note) => (
          <li key={note.topic} className={styles.group}>
            <span className={styles.groupHead}>
              <span className={styles.groupName}>
                {textFor(t, `import.topic.${note.topic}`, note.topic)}
              </span>
              <span className={styles.groupCount}>{note.count}</span>
            </span>
            {note.items && note.items.length > 0 ? (
              <ul className={styles.samples}>
                {note.items.map((item, index) => (
                  <li key={`${item}-${index}`} title={item}>
                    {item}
                  </li>
                ))}
              </ul>
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Schritt 2: Zahlen je Bereich, Haken, nicht uebernommene Posten. */
export function ImportPreviewStep({ flow }: { flow: ImportFlowState }) {
  const { t } = useI18n();
  const report = flow.report;
  if (!report) return null;
  return (
    <div className={styles.step}>
      <ImportSafetyNote />
      <p className={styles.addOnly} role="note">
        {t("import.addOnly")}
      </p>
      <p className={styles.from}>
        {t("import.fromSource", {
          kind: t(`import.kind.${report.source.kind}` as MessageKey),
          origin: report.source.origin ?? t("import.originFile"),
        })}
      </p>
      <div className={styles.areas}>
        {AREAS.map((area) => (
          <AreaCard
            key={area}
            area={area}
            figures={report.areas[area]}
            checked={flow.selected[area]}
            phase="preview"
            onToggle={() => flow.toggleArea(area)}
          />
        ))}
      </div>
      {report.areas.allow.new > 0 ? (
        <p className={styles.addOnly} role="note">
          {t("import.allowWidening")}
        </p>
      ) : null}
      <SkippedGroups report={report} />
      <NoteGroups report={report} />
    </div>
  );
}

/** Schritt 3: Ergebnis, Bericht zum Herunterladen, Hinweis bei Abbruch. */
export function ImportDoneStep({ flow }: { flow: ImportFlowState }) {
  const { t } = useI18n();
  const [failed, setFailed] = useState(false);
  const report = flow.report;
  if (!report) return null;

  const created = AREAS.reduce((sum, area) => sum + report.areas[area].created, 0);

  async function download() {
    if (!report) return;
    setFailed(false);
    try {
      const file = await api.importReport(report.id);
      saveBlob(file.blob, file.fileName);
    } catch {
      setFailed(true);
    }
  }

  return (
    <div className={styles.step}>
      {report.complete ? (
        <p className={styles.result} role="status">
          {t("import.result", { created })}
        </p>
      ) : (
        <p className={styles.incomplete} role="alert">
          {t("import.incomplete", { created })}
        </p>
      )}
      <div className={styles.areas}>
        {AREAS.map((area) => (
          <AreaCard
            key={area}
            area={area}
            figures={report.areas[area]}
            checked={report.selected[area]}
            phase="done"
          />
        ))}
      </div>
      {report.failures.length > 0 ? (
        <section className={styles.block}>
          <h3 className={styles.blockTitle}>{t("import.failures.title")}</h3>
          <ul className={styles.samples}>
            {report.failures.slice(0, 20).map((failure, index) => (
              <li key={`${failure.value}-${index}`} title={failure.error}>
                {failure.value} · {textFor(t, `import.failure.${failure.kind}`, failure.error)}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      <SkippedGroups report={report} />
      <NoteGroups report={report} />
      <div className={styles.probeRow}>
        <button type="button" className={styles.ghost} onClick={() => void download()}>
          {t("import.downloadReport")}
        </button>
        <span className={styles.hint}>{t("import.downloadHint")}</span>
      </div>
      {failed ? (
        <p className={styles.incomplete} role="alert">
          {t("import.downloadFailed")}
        </p>
      ) : null}
    </div>
  );
}
