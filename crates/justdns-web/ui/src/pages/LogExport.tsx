import { useEffect, useState } from "react";

import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import {
  EXPORT_MAX_MINUTES,
  EXPORT_MAX_ROWS,
  api,
  type HistoryFilter,
  type QueryExportOptions,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./LogExport.module.css";
import logStyles from "./Logs.module.css";

type Preset = 60 | 120 | 240 | "custom";

const PRESETS: Preset[] = [60, 120, 240, "custom"];

const FORMATS: { id: QueryExportOptions["format"]; label: string; hint: MessageKey }[] = [
  { id: "txt", label: "TXT", hint: "logs.export.txtHint" },
  { id: "csv", label: "CSV", hint: "logs.export.csvHint" },
  { id: "jsonl", label: "JSON Lines", hint: "logs.export.jsonlHint" },
];

/** Download-Dialog: Zeitraum, Format, optional gzip und Seitenfilter. */
export function LogExport({
  open,
  onClose,
  filter,
}: {
  open: boolean;
  onClose: () => void;
  /** Aktive Seitenfilter, `null` wenn keine gesetzt sind. */
  filter: HistoryFilter | null;
}) {
  const { t, lang, locale } = useI18n();
  const [preset, setPreset] = useState<Preset>(60);
  const [customStr, setCustomStr] = useState("5");
  const [format, setFormat] = useState<QueryExportOptions["format"]>("txt");
  const [delimiter, setDelimiter] = useState<QueryExportOptions["delimiter"]>(
    lang === "de" ? "semicolon" : "comma",
  );
  const [gzip, setGzip] = useState(false);
  const [useFilters, setUseFilters] = useState(false);
  const [started, setStarted] = useState(false);

  // Jedes Oeffnen startet ungefiltert, Trennzeichen passend zur Sprache.
  useEffect(() => {
    if (!open) return;
    setUseFilters(false);
    setStarted(false);
    setDelimiter(lang === "de" ? "semicolon" : "comma");
  }, [open, lang]);

  const nf = new Intl.NumberFormat(locale);
  const customMinutes = /^\d+$/.test(customStr.trim()) ? Number(customStr.trim()) : NaN;
  const minutes = preset === "custom" ? customMinutes : preset;
  const valid = Number.isInteger(minutes) && minutes >= 1 && minutes <= EXPORT_MAX_MINUTES;

  function presetLabel(value: Preset): string {
    if (value === "custom") return t("logs.export.custom");
    if (value === 60) return t("logs.export.hour1");
    return t("logs.export.hours", { n: value / 60 });
  }

  function start() {
    if (!valid) return;
    const url = api.queriesExportUrl(
      { minutes, format, delimiter, gzip, lang },
      useFilters ? filter : null,
    );
    // Der Browser speichert die gestreamte Antwort selbst, ohne Blob im Speicher.
    // `download` verhindert, dass eine Fehlerantwort die App verlaesst.
    const link = document.createElement("a");
    link.href = url;
    link.download = "";
    link.rel = "noopener";
    document.body.appendChild(link);
    link.click();
    link.remove();
    setStarted(true);
  }

  return (
    <Modal open={open} onClose={onClose} title={t("logs.export.title")} variant="wide">
      <p className={styles.intro}>{t("logs.export.intro")}</p>

      <div className={logStyles.field} role="group" aria-labelledby="log-export-period">
        <span className={logStyles.fieldLabel} id="log-export-period">
          {t("logs.export.period")}
        </span>
        <div className={logStyles.chips}>
          {PRESETS.map((value) => (
            <button
              key={String(value)}
              type="button"
              className={logStyles.chip}
              aria-pressed={preset === value}
              onClick={() => setPreset(value)}
            >
              {presetLabel(value)}
            </button>
          ))}
        </div>
      </div>

      {preset === "custom" && (
        <div className={logStyles.field}>
          <label className={logStyles.fieldLabel} htmlFor="log-export-minutes">
            {t("logs.export.minutes")}
          </label>
          <input
            id="log-export-minutes"
            aria-describedby="log-export-minutes-hint"
            className={`${logStyles.input} ${styles.minutes}`}
            type="number"
            inputMode="numeric"
            min={1}
            max={EXPORT_MAX_MINUTES}
            step={1}
            value={customStr}
            aria-invalid={!valid || undefined}
            onChange={(event) => setCustomStr(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") start();
            }}
          />
          <span
            id="log-export-minutes-hint"
            className={valid ? logStyles.fieldHint : styles.error}
            role={valid ? undefined : "alert"}
          >
            {valid
              ? t("logs.export.minutesHint", { max: nf.format(EXPORT_MAX_MINUTES) })
              : t("logs.export.invalidMinutes", { max: nf.format(EXPORT_MAX_MINUTES) })}
          </span>
        </div>
      )}

      <div className={logStyles.field} role="group" aria-labelledby="log-export-format">
        <span className={logStyles.fieldLabel} id="log-export-format">
          {t("logs.export.format")}
        </span>
        <div className={logStyles.chips}>
          {FORMATS.map((option) => (
            <button
              key={option.id}
              type="button"
              className={logStyles.chip}
              aria-pressed={format === option.id}
              onClick={() => setFormat(option.id)}
            >
              {option.label}
            </button>
          ))}
        </div>
        <span className={logStyles.fieldHint}>
          {t(FORMATS.find((option) => option.id === format)?.hint ?? "logs.export.txtHint")}
        </span>
      </div>

      {format === "csv" && (
        <div className={logStyles.field} role="group" aria-labelledby="log-export-delimiter">
          <span className={logStyles.fieldLabel} id="log-export-delimiter">
            {t("logs.export.delimiter")}
          </span>
          <div className={logStyles.chips}>
            {(["semicolon", "comma"] as const).map((value) => (
              <button
                key={value}
                type="button"
                className={logStyles.chip}
                aria-pressed={delimiter === value}
                onClick={() => setDelimiter(value)}
              >
                {t(value === "semicolon" ? "logs.export.semicolon" : "logs.export.comma")}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className={styles.switchRow}>
        <div className={styles.switchText}>
          <span className={styles.switchLabel}>{t("logs.export.gzip")}</span>
          <span className={logStyles.fieldHint} id="log-export-gzip-hint">
            {t("logs.export.gzipHint")}
          </span>
        </div>
        <Toggle
          checked={gzip}
          onChange={setGzip}
          label={t("logs.export.gzip")}
          describedBy="log-export-gzip-hint"
        />
      </div>

      {filter && (
        <div className={styles.switchRow}>
          <div className={styles.switchText}>
            <span className={styles.switchLabel}>{t("logs.export.useFilters")}</span>
            <span className={logStyles.fieldHint} id="log-export-filters-hint">
              {t("logs.export.useFiltersHint")}
            </span>
          </div>
          <Toggle
            checked={useFilters}
            onChange={setUseFilters}
            label={t("logs.export.useFilters")}
            describedBy="log-export-filters-hint"
          />
        </div>
      )}

      <p className={styles.limits}>
        {t("logs.export.limits", {
          hours: nf.format(EXPORT_MAX_MINUTES / 60),
          rows: nf.format(EXPORT_MAX_ROWS),
        })}
      </p>

      {started ? (
        <p className={styles.started} role="status">
          {t("logs.export.started")}
        </p>
      ) : null}

      <div className={styles.actions}>
        <button type="button" className={styles.ghostButton} onClick={onClose}>
          {t(started ? "logs.export.close" : "logs.export.cancel")}
        </button>
        <button type="button" className={styles.primaryButton} onClick={start} disabled={!valid}>
          {t("logs.export.start")}
        </button>
      </div>
    </Modal>
  );
}
