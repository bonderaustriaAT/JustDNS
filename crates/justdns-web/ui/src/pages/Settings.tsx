import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type FormEvent,
  type ReactNode,
  type SelectHTMLAttributes,
} from "react";
import { createPortal } from "react-dom";
import { NavLink, useNavigate } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import {
  ApiError,
  api,
  DEFAULT_MODULES,
  type BackupProtocol,
  type BackupSyncInput,
  type CertListItem,
  type ForwardTarget,
  type MailProvider,
  type MailProviderInfo,
  type MailSecurity,
  type MethodKind,
  type ModulesSettings,
  type NotificationMethod,
  type PortalSettings,
  type TlsSettings,
  type TlsStatus,
} from "../lib/api";
import { bytesToBase64, looksEncrypted } from "../lib/backupFile";
import { useJustHomeAvailable } from "../lib/home";
import { ICONS } from "../lib/icons";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { saveBlob } from "../lib/saveBlob";
import { holdAppUpdate } from "../lib/swUpdate";
import { useAuth } from "../state/auth";
import {
  useSettings,
  type BlockResponse,
  type CustomTransport,
  type CustomUpstream,
  type NotificationSettings,
  type Settings as SettingsState,
  type SpeedProfile,
  type UpstreamMode,
  type WebhookFormat,
} from "../state/settings";
import styles from "./Settings.module.css";

/** A short list of common IANA time zones offered as datalist suggestions for
 *  the schedule time zone. Any valid IANA name can still be typed; an unknown
 *  one falls back to UTC on the server. */
const COMMON_TIMEZONES = [
  "UTC",
  "Europe/Vienna",
  "Europe/Berlin",
  "Europe/Zurich",
  "Europe/London",
  "Europe/Paris",
  "Europe/Madrid",
  "Europe/Rome",
  "Europe/Amsterdam",
  "Europe/Warsaw",
  "Europe/Athens",
  "Europe/Istanbul",
  "Europe/Moscow",
  "America/New_York",
  "America/Chicago",
  "America/Denver",
  "America/Los_Angeles",
  "America/Sao_Paulo",
  "Asia/Dubai",
  "Asia/Kolkata",
  "Asia/Singapore",
  "Asia/Shanghai",
  "Asia/Tokyo",
  "Australia/Sydney",
];

/* ---------- Draft layer ----------
   Store-backed edits collect here first; "Speichern" hands them to the store,
   which keeps its partial PUT of only changed keys. */

type SettingsKey = keyof SettingsState;
type Draft = Partial<SettingsState>;

interface DraftValue {
  settings: SettingsState;
  update: <K extends SettingsKey>(key: K, value: SettingsState[K]) => void;
  /** Store keys with unsaved edits. */
  pending: ReadonlySet<SettingsKey>;
}

const DraftContext = createContext<DraftValue | null>(null);

function useDraftSettings(): DraftValue {
  const ctx = useContext(DraftContext);
  if (!ctx) throw new Error("useDraftSettings outside Settings");
  return ctx;
}

/** Leaf-level difference count; plain objects compared per field. */
function diffCount(a: unknown, b: unknown): number {
  if (
    a !== null &&
    b !== null &&
    typeof a === "object" &&
    typeof b === "object" &&
    !Array.isArray(a) &&
    !Array.isArray(b)
  ) {
    const ra = a as Record<string, unknown>;
    const rb = b as Record<string, unknown>;
    let n = 0;
    for (const key of new Set([...Object.keys(ra), ...Object.keys(rb)])) {
      n += diffCount(ra[key], rb[key]);
    }
    return n;
  }
  return JSON.stringify(a) === JSON.stringify(b) ? 0 : 1;
}

/** Unsaved draft kept across in-app navigation, restored on return. Bound to
 *  the user who made it; `origin` holds each section as it was when editing began. */
let parked: { user: string | null; draft: Draft; origin: Draft } = { user: null, draft: {}, origin: {} };

const isPlainObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

/** Only fields edited since `origin`, laid over the current server value. */
function mergeEdited(current: unknown, origin: unknown, edited: unknown): unknown {
  if (!isPlainObject(current) || !isPlainObject(origin) || !isPlainObject(edited)) return edited;
  const out: Record<string, unknown> = { ...current };
  for (const [field, value] of Object.entries(edited)) {
    if (JSON.stringify(value) !== JSON.stringify(origin[field])) out[field] = value;
  }
  return out;
}

/* ---------- Icons ---------- */

function Svg({ children, size = 16 }: { children: ReactNode; size?: number }) {
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={styles.ic}
    >
      {children}
    </svg>
  );
}
const IconCheck = () => (
  <Svg>
    <path d="M5 12.5l4.5 4.5L19 7.5" />
  </Svg>
);
const IconX = () => (
  <Svg>
    <path d="M6 6l12 12M18 6L6 18" />
  </Svg>
);
const IconPlus = () => (
  <Svg>
    <path d="M12 5v14M5 12h14" />
  </Svg>
);
const IconAlert = () => (
  <Svg>
    <path d="M12 3.5l9.5 16.5h-19z" />
    <path d="M12 10v4.5M12 17.5v.01" />
  </Svg>
);
const IconTrash = () => (
  <Svg>
    <path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" />
  </Svg>
);
const IconSearch = () => (
  <Svg size={18}>
    <circle cx="11" cy="11" r="7" />
    <path d="M16.5 16.5L21 21" />
  </Svg>
);
const IconCopy = () => (
  <Svg>
    <rect x="9" y="9" width="11" height="11" rx="2" />
    <path d="M5 15V5a1 1 0 0 1 1-1h10" />
  </Svg>
);
const IconLock = () => (
  <Svg size={15}>
    <rect x="4" y="10" width="16" height="11" rx="2" />
    <path d="M8 10V7a4 4 0 0 1 8 0v3" />
  </Svg>
);

/* ---------- Building blocks ---------- */

function Category({
  id,
  title,
  description,
  children,
}: {
  id: string;
  title: string;
  description: string;
  children: ReactNode;
}) {
  return (
    <section className={styles.category} aria-labelledby={`${id}-title`}>
      <header className={styles.paneHead}>
        <h2 id={`${id}-title`} className={styles.paneTitle}>
          {title}
        </h2>
        <p className={styles.paneLede}>{description}</p>
      </header>
      {children}
    </section>
  );
}

function Group({
  title,
  description,
  instant = false,
  hint,
  children,
}: {
  title?: string;
  description?: string;
  /** Longer explanation behind the info marker next to the title. */
  hint?: string;
  /** Section writes through its own endpoint, not the save bar. */
  instant?: boolean;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const id = useId();
  return (
    <div className={styles.grp} role={title ? "group" : undefined} aria-labelledby={title ? id : undefined}>
      {title || instant ? (
        <div className={styles.grpHead}>
          {title ? (
            <h3 id={id} className={styles.grpTitle}>
              {title}
              {hint ? <InfoHint label={title} text={hint} /> : null}
            </h3>
          ) : null}
          {instant ? <span className={styles.instant}>{t("settings.hz.instant")}</span> : null}
        </div>
      ) : null}
      {description ? <p className={styles.grpDesc}>{description}</p> : null}
      {children}
    </div>
  );
}

function Card({ children }: { children: ReactNode }) {
  return <div className={styles.card}>{children}</div>;
}

/** One option line: title, explanation, control. `wide` stacks a field below. */
/** Zahl frei tippen, Grenzen erst beim Verlassen. */
function ClampedNumber({
  value,
  min,
  max,
  label,
  onCommit,
}: {
  value: number;
  min: number;
  max: number;
  label: string;
  onCommit: (value: number) => void;
}) {
  const [raw, setRaw] = useState(String(value));
  useEffect(() => setRaw(String(value)), [value]);
  const commit = () => {
    const next = Math.max(min, Math.min(max, Math.floor(Number(raw)) || min));
    setRaw(String(next));
    if (next !== value) onCommit(next);
  };
  return (
    <input
      className={styles.input}
      data-num
      type="number"
      min={min}
      max={max}
      aria-label={label}
      value={raw}
      onChange={(e) => setRaw(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
      }}
    />
  );
}

function Row({
  label,
  description,
  details,
  control,
  disabled = false,
  wide = false,
}: {
  label: string;
  description?: string;
  details?: string;
  control: ReactNode;
  disabled?: boolean;
  wide?: boolean;
}) {
  const hint = details && details !== description ? details : undefined;
  return (
    <div className={styles.opt} data-disabled={disabled || undefined} data-wide={wide || undefined}>
      <div className={styles.optText}>
        <span className={styles.optLabel}>
          {label}
          {hint ? <InfoHint label={label} text={hint} /> : null}
        </span>
        {description ? <span className={styles.optDesc}>{description}</span> : null}
      </div>
      <div className={styles.optCtl}>{control}</div>
    </div>
  );
}

/** A note line inside a card, or standalone. */
function Note({
  tone = "info",
  children,
}: {
  tone?: "info" | "warn" | "error";
  children: ReactNode;
}) {
  return (
    <div className={styles.note} data-tone={tone} role={tone === "error" ? "alert" : undefined}>
      {tone !== "info" ? <IconAlert /> : null}
      <div>{children}</div>
    </div>
  );
}

interface ChoiceOption<T extends string> {
  value: T;
  title: string;
  desc?: string;
}

/** Either-or choice as selectable cards (native radios underneath). */
function Choice<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: ChoiceOption<T>[];
  onChange: (next: T) => void;
}) {
  const name = useId();
  return (
    <div
      className={styles.choice}
      role="radiogroup"
      aria-label={label}
      data-cols={options.length}
    >
      {options.map((option) => (
        <label key={option.value} className={styles.choiceItem}>
          <input
            type="radio"
            name={name}
            value={option.value}
            checked={value === option.value}
            onChange={() => onChange(option.value)}
          />
          <b>{option.title}</b>
          {option.desc ? <span>{option.desc}</span> : null}
        </label>
      ))}
    </div>
  );
}

/** Inline result next to an action button. */
function Status({ tone, children }: { tone: "ok" | "error"; children: ReactNode }) {
  return (
    <span className={styles.status} data-tone={tone} role={tone === "error" ? "alert" : "status"}>
      {tone === "ok" ? <IconCheck /> : <IconX />}
      {children}
    </span>
  );
}

function Select({
  children,
  ...rest
}: SelectHTMLAttributes<HTMLSelectElement> & { children: ReactNode }) {
  return (
    <span className={styles.selectWrap}>
      <select className={styles.select} {...rest}>
        {children}
      </select>
    </span>
  );
}

/* ---------- Cache ---------- */

/** The "clear DNS cache" action: a one-shot button that drops every cached
 *  answer, with a short confirmation once it is done. */
function ClearCacheButton() {
  const { t } = useI18n();
  const [state, setState] = useState<"idle" | "busy" | "done" | "error">("idle");

  async function clear() {
    setState("busy");
    try {
      await api.clearCache();
      setState("done");
      window.setTimeout(() => setState("idle"), 2500);
    } catch {
      setState("error");
    }
  }

  return (
    <div className={styles.action}>
      {state === "done" ? <Status tone="ok">{t("settings.clearCacheDone")}</Status> : null}
      {state === "error" ? <Status tone="error">{t("settings.clearCacheError")}</Status> : null}
      <button
        type="button"
        className={styles.btnGhost}
        data-size="sm"
        data-busy={state === "busy" || undefined}
        onClick={clear}
        disabled={state === "busy"}
      >
        {state === "busy" ? t("settings.clearCacheBusy") : t("settings.clearCacheButton")}
      </button>
    </div>
  );
}

/* ---------- Backup ---------- */

/** Export the whole configuration to a file, and restore one. Export encrypts
 *  the backup with a password the operator types twice and downloads it; restore
 *  reads a chosen file, asks for its password when it is encrypted, confirms,
 *  applies it on the server and reloads so every view reflects the restored data. */
function BackupSection() {
  const { t } = useI18n();
  const fileRef = useRef<HTMLInputElement>(null);
  const [exportState, setExportState] = useState<"idle" | "busy" | "error">("idle");
  const [exportPw, setExportPw] = useState("");
  const [exportPw2, setExportPw2] = useState("");
  const [importState, setImportState] = useState<"idle" | "busy" | "done" | "error">("idle");
  const [importError, setImportError] = useState<string | null>(null);
  const [restorePw, setRestorePw] = useState("");
  // The base64 backup file awaiting the confirm step (with whether it is
  // encrypted), or null when none is pending.
  const [pending, setPending] = useState<{ file: string; encrypted: boolean } | null>(null);
  const mismatchId = useId();

  const mismatch = exportPw !== "" && exportPw2 !== "" && exportPw !== exportPw2;
  const canExport = exportPw !== "" && exportPw === exportPw2 && exportState !== "busy";

  async function download() {
    if (!canExport) return;
    setExportState("busy");
    try {
      const blob = await api.downloadBackup(exportPw);
      const stamp = new Date().toISOString().slice(0, 10);
      saveBlob(blob, `justdns-backup-${stamp}.jdbak`);
      setExportState("idle");
      setExportPw("");
      setExportPw2("");
    } catch {
      setExportState("error");
    }
  }

  async function onFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    // Clear the input so the same file can be picked again after a cancel.
    event.target.value = "";
    if (!file) return;
    setImportState("idle");
    setImportError(null);
    setRestorePw("");
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      setPending({ file: bytesToBase64(bytes), encrypted: looksEncrypted(bytes) });
    } catch {
      setImportState("error");
      setImportError(t("settings.backupImportInvalid"));
    }
  }

  async function confirmRestore() {
    if (!pending) return;
    setImportState("busy");
    try {
      await api.restoreBackup(pending.file, pending.encrypted ? restorePw : undefined);
      setPending(null);
      setRestorePw("");
      setImportState("done");
      // Reload so settings, lists and rewrites views all show the restored data.
      window.setTimeout(() => window.location.reload(), 1200);
    } catch (error) {
      setPending(null);
      setRestorePw("");
      setImportState("error");
      setImportError(error instanceof ApiError ? error.message : t("settings.backupImportError"));
    }
  }

  return (
    <>
      <Row
        wide
        label={t("settings.backupExportLabel")}
        description={t("settings.backupExportDesc")}
        details={t("settings.backupExportDetails")}
        control={
          <div className={styles.stack}>
            <span className={styles.fieldLabel}>
              <IconLock />
              {t("settings.backupExportPassword")}
            </span>
            <div className={styles.pair}>
              <input
                type="password"
                className={styles.input}
                value={exportPw}
                autoComplete="new-password"
                placeholder={t("settings.backupExportPasswordPlaceholder")}
                aria-label={t("settings.backupExportPassword")}
                onChange={(event) => setExportPw(event.target.value)}
              />
              <input
                type="password"
                className={styles.input}
                value={exportPw2}
                autoComplete="new-password"
                placeholder={t("settings.backupExportPasswordConfirmPlaceholder")}
                aria-label={t("settings.backupExportPasswordConfirm")}
                aria-invalid={mismatch || undefined}
                aria-describedby={mismatchId}
                onChange={(event) => setExportPw2(event.target.value)}
              />
            </div>
            {mismatch ? (
              <span id={mismatchId} className={styles.fieldError}>
                <IconX />
                {t("settings.backupExportPasswordMismatch")}
              </span>
            ) : (
              <span id={mismatchId} className={styles.fieldHint}>
                {t("settings.backupExportPasswordHint")}
              </span>
            )}
            <div className={styles.actionStart}>
              <button
                type="button"
                className={styles.btn}
                data-size="sm"
                data-busy={exportState === "busy" || undefined}
                onClick={download}
                disabled={!canExport}
              >
                {exportState === "busy"
                  ? t("settings.backupExportBusy")
                  : t("settings.backupExportButton")}
              </button>
              {exportState === "error" ? (
                <Status tone="error">{t("settings.backupExportError")}</Status>
              ) : null}
            </div>
          </div>
        }
      />
      <Row
        label={t("settings.backupImportLabel")}
        description={t("settings.backupImportDesc")}
        details={t("settings.backupImportDetails")}
        control={
          <div className={styles.action}>
            <input
              ref={fileRef}
              type="file"
              accept=".jdbak,application/json,.json,application/octet-stream"
              className={styles.fileInput}
              onChange={onFile}
              tabIndex={-1}
              aria-hidden="true"
            />
            {importState === "done" ? (
              <Status tone="ok">{t("settings.backupImportDone")}</Status>
            ) : null}
            {importState === "error" ? (
              <Status tone="error">{importError ?? t("settings.backupImportError")}</Status>
            ) : null}
            <button
              type="button"
              className={styles.btnGhost}
              data-size="sm"
              data-busy={importState === "busy" || undefined}
              onClick={() => fileRef.current?.click()}
              disabled={importState === "busy"}
            >
              {importState === "busy"
                ? t("settings.backupImportBusy")
                : t("settings.backupImportButton")}
            </button>
          </div>
        }
      />
      {pending !== null ? (
        <ConfirmDialog
          title={t("settings.backupRestoreConfirmTitle")}
          body={t("settings.backupRestoreConfirmBody")}
          details={
            pending.encrypted ? (
              <div className={styles.encField}>
                <input
                  type="password"
                  className={styles.input}
                  value={restorePw}
                  autoComplete="off"
                  placeholder={t("settings.backupRestorePasswordPlaceholder")}
                  aria-label={t("settings.backupRestorePassword")}
                  onChange={(event) => setRestorePw(event.target.value)}
                />
              </div>
            ) : undefined
          }
          confirmLabel={t("settings.backupRestoreConfirm")}
          cancelLabel={t("settings.backupRestoreCancel")}
          busy={importState === "busy"}
          onConfirm={confirmRestore}
          onCancel={() => {
            setPending(null);
            setRestorePw("");
          }}
        />
      ) : null}
    </>
  );
}

/** The network protocols the scheduled backup can speak, in segment order. */
const BACKUP_PROTOCOLS: BackupProtocol[] = ["smb", "nfs"];

/** The scheduled off-box backup card (status first): facts up top, then the
 *  run/test actions, with target and access tucked behind an expander. It
 *  reads and writes its own `/api/backup/sync` endpoint rather than the shared
 *  settings store, since the two secrets are write-only and never round-trip. */
function AutoBackupSection() {
  const { t, locale } = useI18n();

  const [form, setForm] = useState({
    enabled: false,
    protocol: "smb" as BackupProtocol,
    host: "",
    share: "",
    path: "",
    username: "",
    domain: "",
    intervalHours: 24,
    keep: 14,
  });
  // Secret drafts: empty keeps whatever is stored on the box.
  const [pw, setPw] = useState("");
  const [bpw, setBpw] = useState("");
  const [meta, setMeta] = useState({
    hasPassword: false,
    hasBackupPassword: false,
    lastRunMs: 0,
    lastOk: false,
    lastError: "",
  });
  const [loaded, setLoaded] = useState(false);
  // Absent on older servers: treat as available.
  const [nfsAvailable, setNfsAvailable] = useState(true);
  const [editing, setEditing] = useState(false);
  const [testState, setTestState] = useState<"idle" | "busy" | "ok" | "error">("idle");
  const [testError, setTestError] = useState("");
  const [runState, setRunState] = useState<"idle" | "busy" | "ok" | "error">("idle");
  const [runError, setRunError] = useState("");
  const [saveState, setSaveState] = useState<"idle" | "busy" | "ok" | "error">("idle");
  const [saveError, setSaveError] = useState("");
  // True once an editable field changed since the last save, so blur and the
  // action buttons only write (and audit) when something actually moved.
  const dirty = useRef(false);
  const configId = useId();

  useEffect(() => {
    const ctrl = new AbortController();
    api
      .backupSync(ctrl.signal)
      .then((info) => {
        setForm({
          enabled: info.enabled,
          protocol: info.protocol,
          host: info.host,
          share: info.share,
          path: info.path,
          username: info.username,
          domain: info.domain,
          intervalHours: info.intervalHours,
          keep: info.keep,
        });
        setMeta({
          hasPassword: info.hasPassword,
          hasBackupPassword: info.hasBackupPassword,
          lastRunMs: info.lastRunMs,
          lastOk: info.lastOk,
          lastError: info.lastError,
        });
        setNfsAvailable(info.nfsAvailable !== false);
        setLoaded(true);
      })
      // Leave `loaded` false on failure so the card stays disabled rather than
      // offering defaults that a save would write over the real stored config.
      .catch(() => {});
    return () => ctrl.abort();
  }, []);

  async function persist(next = form) {
    // Never persist before a successful load, or an edit would clobber the
    // stored target with the empty defaults shown while unloaded.
    if (!loaded) return;
    const input: BackupSyncInput = {
      enabled: next.enabled,
      protocol: next.protocol,
      host: next.host.trim(),
      share: next.share.trim(),
      path: next.path.trim(),
      username: next.username,
      domain: next.domain,
      intervalHours: next.intervalHours,
      keep: next.keep,
      password: pw ? pw : undefined,
      backupPassword: bpw ? bpw : undefined,
    };
    const info = await api.saveBackupSync(input);
    setMeta({
      hasPassword: info.hasPassword,
      hasBackupPassword: info.hasBackupPassword,
      lastRunMs: info.lastRunMs,
      lastOk: info.lastOk,
      lastError: info.lastError,
    });
    if (pw) setPw("");
    if (bpw) setBpw("");
    dirty.current = false;
    return info;
  }

  // Toggle and the protocol segment save at once; text and number fields save on
  // blur (below) so typing is not interrupted.
  function patchNow(p: Partial<typeof form>) {
    const next = { ...form, ...p };
    setForm(next);
    void persist(next).catch(() => {});
  }

  function flush() {
    if (dirty.current) void persist().catch(() => {});
  }

  async function test() {
    setTestState("busy");
    setTestError("");
    try {
      if (dirty.current) await persist();
      await api.testBackupSync();
      setTestState("ok");
    } catch (error) {
      setTestState("error");
      setTestError(error instanceof ApiError ? error.message : "");
    }
  }

  async function run() {
    setRunState("busy");
    setRunError("");
    try {
      if (dirty.current) await persist();
      await api.runBackupSync();
      const info = await api.backupSync();
      setMeta({
        hasPassword: info.hasPassword,
        hasBackupPassword: info.hasBackupPassword,
        lastRunMs: info.lastRunMs,
        lastOk: info.lastOk,
        lastError: info.lastError,
      });
      setRunState("ok");
    } catch (error) {
      setRunState("error");
      setRunError(error instanceof ApiError ? error.message : "");
    }
  }

  // Explicit "save connection": the fields also persist on blur, but creating a
  // connection reads oddly without a clear save affordance, so this writes the
  // whole form on demand and shows the outcome.
  async function save() {
    setSaveState("busy");
    setSaveError("");
    try {
      await persist();
      setSaveState("ok");
    } catch (error) {
      setSaveState("error");
      setSaveError(error instanceof ApiError ? error.message : "");
    }
  }

  const lastText =
    meta.lastRunMs === 0
      ? t("settings.autoBackupNever")
      : new Date(meta.lastRunMs).toLocaleString(locale, {
          dateStyle: "medium",
          timeStyle: "short",
        });
  const lastTone = meta.lastRunMs === 0 ? "none" : meta.lastOk ? "ok" : "bad";
  const canRun = form.host.trim() !== "" && form.share.trim() !== "";
  const needsBackupPassword = form.enabled && !meta.hasBackupPassword && bpw === "";

  const textInput = (
    labelKey: MessageKey,
    value: string,
    onChange: (v: string) => void,
    opts: { placeholderKey?: MessageKey; secret?: boolean; stored?: boolean; hintKey?: MessageKey } = {},
  ) => (
    <label className={styles.field}>
      <span className={styles.fieldLabel}>{t(labelKey)}</span>
      <input
        type={opts.secret ? "password" : "text"}
        className={styles.input}
        value={value}
        autoComplete={opts.secret ? "new-password" : "off"}
        spellCheck={false}
        placeholder={
          opts.secret && opts.stored
            ? t("settings.autoBackupSecretStored")
            : opts.placeholderKey
              ? t(opts.placeholderKey)
              : ""
        }
        onChange={(event) => {
          dirty.current = true;
          onChange(event.target.value);
        }}
        onBlur={flush}
      />
      {opts.hintKey ? <span className={styles.fieldHint}>{t(opts.hintKey)}</span> : null}
    </label>
  );

  const numberInput = (labelKey: MessageKey, value: number, onChange: (v: number) => void) => (
    <label className={styles.field}>
      <span className={styles.fieldLabel}>{t(labelKey)}</span>
      <input
        type="number"
        min={1}
        className={styles.input}
        data-num
        value={value}
        onChange={(event) => {
          dirty.current = true;
          onChange(Math.max(1, Math.floor(Number(event.target.value) || 1)));
        }}
        onBlur={flush}
      />
    </label>
  );

  return (
    <Card>
      <Row
        label={t("settings.autoBackupLabel")}
        description={t("settings.autoBackupDesc")}
        control={
          <Toggle
            label={t("settings.autoBackupLabel")}
            checked={form.enabled}
            disabled={!loaded}
            onChange={(next) => patchNow({ enabled: next })}
          />
        }
      />

      <dl className={styles.facts}>
        <div>
          <dt>{t("settings.autoBackupMetricLast")}</dt>
          <dd data-tone={lastTone}>{lastText}</dd>
        </div>
        <div>
          <dt>{t("settings.autoBackupMetricInterval")}</dt>
          <dd>{t("settings.autoBackupEveryHours", { h: form.intervalHours })}</dd>
        </div>
        <div>
          <dt>{t("settings.autoBackupMetricKeep")}</dt>
          <dd>
            {form.keep} {t("settings.autoBackupKeepUnit")}
          </dd>
        </div>
      </dl>

      {meta.lastError ? (
        <Note tone="error">{t("settings.autoBackupLastError", { error: meta.lastError })}</Note>
      ) : null}
      {needsBackupPassword ? <Note tone="warn">{t("settings.autoBackupNeedsPassword")}</Note> : null}

      <div className={styles.cardActions}>
        <button
          type="button"
          className={styles.btnGhost}
          data-size="sm"
          data-busy={runState === "busy" || undefined}
          onClick={run}
          disabled={runState === "busy" || !canRun}
        >
          {runState === "busy" ? t("settings.autoBackupRunBusy") : t("settings.autoBackupRun")}
        </button>
        <button
          type="button"
          className={styles.btnGhost}
          data-size="sm"
          data-busy={testState === "busy" || undefined}
          onClick={test}
          disabled={testState === "busy" || !canRun}
        >
          {testState === "busy" ? t("settings.autoBackupTestBusy") : t("settings.autoBackupTest")}
        </button>
        <button
          type="button"
          className={styles.linkButton}
          onClick={() => setEditing((open) => !open)}
          aria-expanded={editing}
          aria-controls={configId}
        >
          {editing ? t("settings.autoBackupEditClose") : t("settings.autoBackupEdit")}
        </button>
        <div className={styles.cardActionsStatus}>
          {runState === "ok" ? <Status tone="ok">{t("settings.autoBackupRunOk")}</Status> : null}
          {runState === "error" ? (
            <Status tone="error">{runError || t("settings.autoBackupRunError")}</Status>
          ) : null}
          {testState === "ok" ? <Status tone="ok">{t("settings.autoBackupTestOk")}</Status> : null}
          {testState === "error" ? (
            <Status tone="error">{testError || t("settings.autoBackupTestError")}</Status>
          ) : null}
        </div>
      </div>

      {editing ? (
        <div id={configId} className={styles.config}>
          <div className={styles.field}>
            <span className={styles.fieldLabel}>{t("settings.autoBackupProtocol")}</span>
            <div className={styles.seg} role="group" aria-label={t("settings.autoBackupProtocol")}>
              {BACKUP_PROTOCOLS.filter((proto) => proto !== "nfs" || nfsAvailable).map((proto) => (
                <button
                  key={proto}
                  type="button"
                  className={styles.segBtn}
                  aria-pressed={form.protocol === proto}
                  onClick={() => patchNow({ protocol: proto })}
                >
                  {t(`settings.autoBackupProto.${proto}` as MessageKey)}
                </button>
              ))}
            </div>
          </div>
          {!nfsAvailable ? (
            <Note tone="warn">
              {t(
                form.protocol === "nfs"
                  ? "settings.autoBackupNfsUnavailableSet"
                  : "settings.autoBackupNfsUnavailable",
              )}
            </Note>
          ) : form.protocol === "nfs" ? (
            <Note tone="warn">{t("settings.autoBackupNfsHint")}</Note>
          ) : null}

          <div className={styles.fieldGrid}>
            {textInput("settings.autoBackupHost", form.host, (v) => setForm({ ...form, host: v }), {
              placeholderKey: "settings.autoBackupHostPlaceholder",
            })}
            {textInput(
              "settings.autoBackupShare",
              form.share,
              (v) => setForm({ ...form, share: v }),
              { placeholderKey: "settings.autoBackupSharePlaceholder" },
            )}
            {textInput("settings.autoBackupPath", form.path, (v) => setForm({ ...form, path: v }), {
              placeholderKey: "settings.autoBackupPathPlaceholder",
            })}
            {form.protocol === "smb"
              ? textInput(
                  "settings.autoBackupUsername",
                  form.username,
                  (v) => setForm({ ...form, username: v }),
                  { placeholderKey: "settings.autoBackupUsernamePlaceholder" },
                )
              : null}
            {form.protocol === "smb"
              ? textInput("settings.autoBackupPassword", pw, setPw, {
                  secret: true,
                  stored: meta.hasPassword,
                })
              : null}
            {form.protocol === "smb"
              ? textInput(
                  "settings.autoBackupDomain",
                  form.domain,
                  (v) => setForm({ ...form, domain: v }),
                  { placeholderKey: "settings.autoBackupDomainPlaceholder" },
                )
              : null}
            {textInput("settings.autoBackupBackupPassword", bpw, setBpw, {
              secret: true,
              stored: meta.hasBackupPassword,
              hintKey: "settings.autoBackupBackupPasswordHint",
            })}
            {numberInput("settings.autoBackupInterval", form.intervalHours, (v) =>
              setForm({ ...form, intervalHours: v }),
            )}
            {numberInput("settings.autoBackupKeep", form.keep, (v) => setForm({ ...form, keep: v }))}
          </div>

          <div className={styles.actionStart}>
            <button
              type="button"
              className={styles.btn}
              data-size="sm"
              data-busy={saveState === "busy" || undefined}
              onClick={save}
              disabled={saveState === "busy" || !loaded}
            >
              {saveState === "busy" ? t("settings.autoBackupSaveBusy") : t("settings.autoBackupSave")}
            </button>
            {saveState === "ok" ? <Status tone="ok">{t("settings.autoBackupSaveOk")}</Status> : null}
            {saveState === "error" ? (
              <Status tone="error">{saveError || t("settings.autoBackupSaveError")}</Status>
            ) : null}
          </div>
        </div>
      ) : null}
    </Card>
  );
}

/* ---------- Categories ---------- */

type SettingsGroup = "allgemein" | "dns";

interface CategoryMeta {
  id: string;
  titleKey: MessageKey;
  /** Which rail group the category sits under. */
  group: SettingsGroup;
  /** A key holding space-separated search terms, so the search field finds a
   *  category by what it contains (e.g. "ipv6") and not only by its title. */
  keywordKey: MessageKey;
}

/** The rail groups, in display order. */
const SETTINGS_GROUPS: SettingsGroup[] = ["allgemein", "dns"];

/* ---------- Upstream ---------- */

/** The upstream selection modes, in the order the dropdown lists them. Each maps
 *  to a `settings.mode.<mode>` label key. */
const UPSTREAM_MODES: UpstreamMode[] = ["racing", "fallback", "balanced", "rules"];

/** The speed profiles, most private first, fastest last. Each maps to
 *  `settings.profile.<profile>` label and `settings.profile.<profile>Desc` keys. */
const PROFILES: SpeedProfile[] = ["privacy", "balanced", "speed"];

/** The resolvers each profile uses. Mirrors `profile_resolvers` in the Rust
 *  binary, so the list shown here matches what actually answers queries. */
const PROFILE_RESOLVERS: Record<SpeedProfile, { ip: string; host: string }[]> = {
  privacy: [
    { ip: "86.54.11.1", host: "protective.joindns4.eu" },
    { ip: "9.9.9.9", host: "dns.quad9.net" },
  ],
  balanced: [
    { ip: "86.54.11.1", host: "protective.joindns4.eu" },
    { ip: "1.1.1.1", host: "cloudflare-dns.com" },
  ],
  speed: [
    { ip: "1.1.1.1", host: "cloudflare-dns.com" },
    { ip: "8.8.8.8", host: "dns.google" },
  ],
};

/** The transports a custom resolver can use, in dropdown order. */
const TRANSPORTS: CustomTransport[] = ["plain", "dot", "doh"];

/** A permissive check that a string looks like an IPv4 or IPv6 literal, enough
 *  to flag an obviously wrong entry in the UI; the server validates for real. */
function looksLikeIp(value: string): boolean {
  const v = value.trim();
  if (v === "") return false;
  if (v.includes(":")) return /^[0-9a-fA-F:]+$/.test(v) && (v.match(/:/g)?.length ?? 0) >= 2;
  const parts = v.split(".");
  return parts.length === 4 && parts.every((p) => /^\d{1,3}$/.test(p) && Number(p) <= 255);
}

/** Hostname (mit Punkt) oder IP-Literal, wie ihn ein TLS-Zertifikat nennt. */
function looksLikeHost(value: string): boolean {
  const v = value.trim().replace(/\.$/, "");
  if (looksLikeIp(v)) return true;
  return v.length <= 253 && /^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/i.test(v);
}

/** Wie der Server: `/...`, max. 128 Zeichen, ohne Leer-/Steuerzeichen. */
function validDohPath(path: string): boolean {
  return path.startsWith("/") && path.length > 1 && path.length <= 128 && !/[\s\x00-\x1f\x7f]/.test(path);
}

/** DoT: `host[:port]` (optional `tls://`), DoH: `[https://]host[:port][/pfad]`.
 *  Ungueltiger Port bleibt Teil des Hosts, damit die Eingabe erhalten bleibt. */
function parseServer(
  transport: CustomTransport,
  text: string,
): Pick<CustomUpstream, "serverName" | "port" | "path"> {
  let rest = text.trim().replace(transport === "doh" ? /^https:\/\//i : /^tls:\/\//i, "");
  let path: string | null = null;
  if (transport === "doh") {
    const slash = rest.indexOf("/");
    if (slash >= 0) {
      path = rest.slice(slash);
      rest = rest.slice(0, slash);
      // Nur "/" = Standardpfad.
      if (path === "/") path = null;
    }
  }
  let port: number | null = null;
  const m = /^(.*[^:]):(\d{1,5})$/.exec(rest);
  if (m && !m[1].includes(":") && Number(m[2]) >= 1 && Number(m[2]) <= 65535) {
    rest = m[1];
    port = Number(m[2]);
  }
  return { serverName: rest || null, port, path };
}

/** Anzeige-/Eingabeform passend zu `parseServer`. */
function serverText(entry: CustomUpstream): string {
  const host = (entry.serverName ?? "").trim();
  const port = entry.port !== null ? `:${entry.port}` : "";
  if (entry.transport === "doh") return host ? `https://${host}${port}${entry.path ?? ""}` : "";
  return `${host}${port}`;
}

/** Plain: IP noetig. DoT/DoH: Hostname noetig, IP optional (sonst Bootstrap). */
function customUpstreamValid(entry: CustomUpstream): boolean {
  if (entry.transport === "plain") return looksLikeIp(entry.address);
  if (!looksLikeHost(entry.serverName ?? "")) return false;
  if (entry.address.trim() && !looksLikeIp(entry.address)) return false;
  const path = entry.path ?? "";
  if (path && !validDohPath(path)) return false;
  return true;
}

type ProbeResult =
  | { kind: "busy" }
  | { kind: "ok"; ms: number }
  | { kind: "bad"; message: string };

/** Probe one resolver from this node via the forwarding test endpoint. */
async function probeUpstream(target: ForwardTarget, limited: string, failed: string): Promise<ProbeResult> {
  try {
    const report = await api.testForwardRule(
      {
        name: "Upstream",
        enabled: true,
        kind: "domain",
        zone: "example.com",
        network: "",
        targets: [target],
        devices: [],
        groups: [],
        filter: false,
        dnssec: false,
        namesInLog: false,
        note: "",
      },
      "example.com",
    );
    const check = report.targets[0];
    if (check?.ok) return { kind: "ok", ms: check.latencyMs ?? 0 };
    return { kind: "bad", message: check?.error ?? failed };
  } catch (error) {
    if (error instanceof ApiError && error.status === 429) return { kind: "bad", message: limited };
    return { kind: "bad", message: error instanceof ApiError ? error.message : failed };
  }
}

function targetAddress(entry: CustomUpstream): string {
  const addr = entry.address.trim();
  if (entry.port === null) return addr;
  if (!addr) return `:${entry.port}`;
  return addr.includes(":") ? `[${addr}]:${entry.port}` : `${addr}:${entry.port}`;
}

/** Test button plus its result, per upstream row. */
function useProbes() {
  const { t } = useI18n();
  const [results, setResults] = useState<Record<string, ProbeResult>>({});
  const run = useCallback(
    async (key: string, target: ForwardTarget) => {
      setResults((prev) => ({ ...prev, [key]: { kind: "busy" } }));
      const result = await probeUpstream(
        target,
        t("settings.hz.testLimited"),
        t("settings.hz.testFail"),
      );
      setResults((prev) => ({ ...prev, [key]: result }));
    },
    [t],
  );
  return { results, run };
}

function ProbeResultView({ result }: { result: ProbeResult | undefined }) {
  const { t } = useI18n();
  if (!result || result.kind === "busy") return <span className={styles.res} aria-live="polite" />;
  return (
    <span className={styles.res} data-tone={result.kind} aria-live="polite" title={result.kind === "bad" ? result.message : undefined}>
      {result.kind === "ok" ? <IconCheck /> : <IconX />}
      {result.kind === "ok" ? t("settings.hz.testOk", { ms: result.ms }) : t("settings.hz.testFail")}
    </span>
  );
}

function ProbeButton({ result, onClick }: { result: ProbeResult | undefined; onClick: () => void }) {
  const { t } = useI18n();
  const busy = result?.kind === "busy";
  return (
    <button
      type="button"
      className={styles.btnGhost}
      data-size="sm"
      data-busy={busy || undefined}
      disabled={busy}
      onClick={onClick}
    >
      {busy ? t("settings.hz.testBusy") : result ? t("settings.hz.testAgain") : t("settings.hz.test")}
    </button>
  );
}

function TransportTag({ transport }: { transport: CustomTransport }) {
  const { t } = useI18n();
  const label =
    transport === "dot"
      ? t("settings.dot")
      : transport === "doh"
        ? t("settings.hz.tagDoh")
        : t("settings.plaintext");
  return (
    <span className={styles.tag} data-warn={transport === "plain" || undefined}>
      {label}
    </span>
  );
}

/** The active profile's resolvers as read-only rows with a reachability test. */
function ProfileResolvers() {
  const { settings } = useDraftSettings();
  const { results, run } = useProbes();
  const transport: CustomTransport = settings.encryptUpstream ? "dot" : "plain";
  return (
    <Card>
      {PROFILE_RESOLVERS[settings.speedProfile].map((resolver) => {
        const key = `${resolver.ip}|${transport}`;
        return (
          <div key={resolver.ip} className={styles.up}>
            <div className={styles.upMain}>
              <span className={styles.upName}>
                {resolver.host}
                <TransportTag transport={transport} />
              </span>
              <span className={styles.upAddr}>{resolver.ip}</span>
            </div>
            <ProbeResultView result={results[key]} />
            <ProbeButton
              result={results[key]}
              onClick={() =>
                run(key, {
                  protocol: transport,
                  address: resolver.ip,
                  serverName: transport === "plain" ? undefined : resolver.host,
                })
              }
            />
          </div>
        );
      })}
    </Card>
  );
}

/** Server-Eingabe einer Zeile mit eigenem Text, damit Tippen nicht springt. */
function ServerField({
  entry,
  onChange,
}: {
  entry: CustomUpstream;
  onChange: (patch: Partial<CustomUpstream>) => void;
}) {
  const { t } = useI18n();
  const [text, setText] = useState(() => serverText(entry));
  const doh = entry.transport === "doh";
  return (
    <label className={styles.field}>
      <span className={styles.fieldLabel}>{t(doh ? "settings.customUrlLabel" : "settings.customHostLabel")}</span>
      <input
        className={styles.input}
        data-mono
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          onChange(parseServer(entry.transport, e.target.value));
        }}
        placeholder={t(doh ? "settings.customUrlPlaceholder" : "settings.customHostPlaceholder")}
        aria-invalid={!looksLikeHost(entry.serverName ?? "") || undefined}
        spellCheck={false}
      />
    </label>
  );
}

/** Editor for the user's own resolver list, shown when "use my own resolvers"
 *  is on. Rows show name, transport and address with a test; an edit opens the
 *  fields in place. The add line validates before it appends. Plain braucht
 *  eine IP, DoT/DoH einen Hostnamen bzw. eine URL, die IP ist dort optional. */
function CustomUpstreamsEditor() {
  const { t } = useI18n();
  const { settings, update } = useDraftSettings();
  const entries = settings.customUpstreams;
  const { results, run } = useProbes();
  const [editing, setEditing] = useState<number | null>(null);

  const [transport, setTransport] = useState<CustomTransport>("dot");
  const [server, setServer] = useState("");
  const [ip, setIp] = useState("");
  const [addError, setAddError] = useState<"ip" | "name" | "path" | null>(null);
  const serverRef = useRef<HTMLInputElement>(null);
  const ipRef = useRef<HTMLInputElement>(null);
  const errId = useId();

  const setEntry = (index: number, patch: Partial<CustomUpstream>) =>
    update(
      "customUpstreams",
      entries.map((entry, i) => (i === index ? { ...entry, ...patch } : entry)),
    );
  const removeEntry = (index: number) => {
    setEditing(null);
    update(
      "customUpstreams",
      entries.filter((_, i) => i !== index),
    );
  };

  function add(event: FormEvent) {
    event.preventDefault();
    if (transport === "plain") {
      if (!looksLikeIp(server)) {
        setAddError("ip");
        serverRef.current?.focus();
        return;
      }
      update("customUpstreams", [
        ...entries,
        { address: server.trim(), port: null, transport, serverName: null, path: null },
      ]);
    } else {
      const parsed = parseServer(transport, server);
      if (!looksLikeHost(parsed.serverName ?? "")) {
        setAddError("name");
        serverRef.current?.focus();
        return;
      }
      if (parsed.path && !validDohPath(parsed.path)) {
        setAddError("path");
        serverRef.current?.focus();
        return;
      }
      if (ip.trim() && !looksLikeIp(ip)) {
        setAddError("ip");
        ipRef.current?.focus();
        return;
      }
      update("customUpstreams", [
        ...entries,
        { address: ip.trim(), transport, ...parsed, serverName: (parsed.serverName ?? "").trim() },
      ]);
    }
    setServer("");
    setIp("");
    setAddError(null);
  }

  const anyValid = entries.some(customUpstreamValid);
  const encrypted = transport !== "plain";
  const serverLabel =
    transport === "plain"
      ? "settings.customAddrLabel"
      : transport === "doh"
        ? "settings.customUrlLabel"
        : "settings.customHostLabel";
  const serverPlaceholder =
    transport === "plain"
      ? "settings.customAddrPlaceholder"
      : transport === "doh"
        ? "settings.customUrlPlaceholder"
        : "settings.customHostPlaceholder";
  const errorText =
    addError === "ip"
      ? t("settings.hz.addErrIp")
      : addError === "path"
        ? t("settings.hz.addErrPath")
        : t("settings.hz.addErrName");

  return (
    <>
      <Card>
        {entries.length === 0 ? (
          <div className={styles.empty}>
            <span className={styles.emptyIcon} aria-hidden="true">
              {ICONS.forwarding}
            </span>
            <p>{t("settings.customEmpty")}</p>
          </div>
        ) : (
          entries.map((entry, index) => {
            const invalid = !customUpstreamValid(entry);
            const key = `${entry.address}|${entry.transport}|${entry.serverName ?? ""}|${entry.port ?? ""}|${entry.path ?? ""}`;
            const open = editing === index;
            const plain = entry.transport === "plain";
            const autoIp = !plain && !entry.address.trim();
            return (
              <div key={index} className={styles.upBlock} data-invalid={invalid || undefined}>
                <div className={styles.up}>
                  <div className={styles.upMain}>
                    <span className={styles.upName}>
                      {(!plain && (entry.serverName ?? "").trim()) || (
                        <span className={styles.mono}>{entry.address || t("settings.customAddrLabel")}</span>
                      )}
                      <TransportTag transport={entry.transport} />
                    </span>
                    {invalid ? (
                      <span className={styles.upAddr}>
                        <span className={styles.invalid}>
                          <IconAlert />
                          {t("settings.hz.invalidRow")}
                        </span>
                      </span>
                    ) : plain ? (
                      entry.port !== null ? <span className={styles.upAddr}>{targetAddress(entry)}</span> : null
                    ) : (
                      <span className={styles.upAddr}>
                        {entry.transport === "doh"
                          ? `${serverText(entry)} · `
                          : entry.port !== null
                            ? `${t("settings.customPort", { port: entry.port })} · `
                            : ""}
                        {autoIp ? t("settings.customIpAuto") : entry.address.trim()}
                      </span>
                    )}
                  </div>
                  <ProbeResultView result={results[key]} />
                  <div className={styles.upActions}>
                    {!invalid ? (
                      <ProbeButton
                        result={results[key]}
                        onClick={() =>
                          run(key, {
                            protocol: entry.transport,
                            address: targetAddress(entry),
                            serverName: plain ? undefined : (entry.serverName ?? undefined),
                            path: entry.transport === "doh" ? (entry.path ?? undefined) : undefined,
                          })
                        }
                      />
                    ) : null}
                    <button
                      type="button"
                      className={styles.btnGhost}
                      data-size="sm"
                      aria-expanded={open}
                      onClick={() => setEditing(open ? null : index)}
                    >
                      {open ? t("settings.hz.editDone") : t("settings.hz.edit")}
                    </button>
                    <button
                      type="button"
                      className={styles.iconBtn}
                      onClick={() => removeEntry(index)}
                      aria-label={t("settings.customRemove")}
                      title={t("settings.customRemove")}
                    >
                      <IconTrash />
                    </button>
                  </div>
                </div>
                {open ? (
                  <div className={styles.upEdit}>
                    <label className={styles.field}>
                      <span className={styles.fieldLabel}>{t("settings.customTransportLabel")}</span>
                      <Select
                        value={entry.transport}
                        onChange={(e) => {
                          const next = e.target.value as CustomTransport;
                          setEntry(index, { transport: next, path: next === "doh" ? entry.path : null });
                        }}
                      >
                        {TRANSPORTS.map((tr) => (
                          <option key={tr} value={tr}>
                            {t(`settings.transport.${tr}` as MessageKey)}
                          </option>
                        ))}
                      </Select>
                    </label>
                    {plain ? null : (
                      <ServerField
                        key={entry.transport}
                        entry={entry}
                        onChange={(patch) => setEntry(index, patch)}
                      />
                    )}
                    <label className={styles.field}>
                      <span className={styles.fieldLabel}>
                        {t(plain ? "settings.customAddrLabel" : "settings.customIpOptLabel")}
                      </span>
                      <input
                        className={styles.input}
                        data-mono
                        value={entry.address}
                        onChange={(e) => setEntry(index, { address: e.target.value })}
                        placeholder={t(plain ? "settings.customAddrPlaceholder" : "settings.customIpOptPlaceholder")}
                        aria-invalid={
                          (plain ? !looksLikeIp(entry.address) : !!entry.address.trim() && !looksLikeIp(entry.address)) ||
                          undefined
                        }
                        spellCheck={false}
                      />
                    </label>
                  </div>
                ) : null}
              </div>
            );
          })
        )}

        <form className={styles.addup} onSubmit={add} noValidate aria-label={t("settings.hz.addAria")}>
          <Select
            value={transport}
            aria-label={t("settings.customTransportLabel")}
            onChange={(e) => {
              setTransport(e.target.value as CustomTransport);
              setAddError(null);
            }}
          >
            {TRANSPORTS.map((tr) => (
              <option key={tr} value={tr}>
                {t(`settings.transport.${tr}` as MessageKey)}
              </option>
            ))}
          </Select>
          <input
            ref={serverRef}
            className={styles.input}
            data-mono
            value={server}
            placeholder={t(serverPlaceholder)}
            aria-label={t(serverLabel)}
            aria-invalid={(addError !== null && (addError !== "ip" || !encrypted)) || undefined}
            aria-describedby={addError ? errId : undefined}
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => {
              setServer(e.target.value);
              setAddError(null);
            }}
          />
          {encrypted ? (
            <input
              ref={ipRef}
              className={styles.input}
              data-mono
              data-narrow
              value={ip}
              placeholder={t("settings.customIpOptPlaceholder")}
              aria-label={t("settings.customIpOptLabel")}
              aria-invalid={(addError === "ip" && encrypted) || undefined}
              aria-describedby={addError ? errId : undefined}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => {
                setIp(e.target.value);
                setAddError(null);
              }}
            />
          ) : null}
          <button type="submit" className={styles.btnGhost} data-size="sm">
            <IconPlus />
            {t("settings.hz.add")}
          </button>
          {addError ? (
            <p id={errId} className={styles.fieldError} role="alert">
              <IconX />
              {errorText}
            </p>
          ) : null}
        </form>
      </Card>
      {entries.length > 0 && !anyValid ? <Note tone="warn">{t("settings.customNoneValid")}</Note> : null}
    </>
  );
}

/* ---------- Certificates, TLS ---------- */

/** The block-response choices: null IP (0.0.0.0 / ::) or NXDOMAIN. */
const BLOCK_RESPONSES: BlockResponse[] = ["null-ip", "nx-domain"];

/** Load the certificate catalogue once, for the DoT/DoH and module web
 *  selectors. Returns `null` while loading, `[]` when the store is unavailable
 *  (so the caller can show a notice), or the list. */
function useCertList(): CertListItem[] | null {
  const [certs, setCerts] = useState<CertListItem[] | null>(null);
  useEffect(() => {
    let cancelled = false;
    api
      .certs()
      .then((list) => !cancelled && setCerts(list))
      .catch(() => !cancelled && setCerts([]));
    return () => {
      cancelled = true;
    };
  }, []);
  return certs;
}

/** A dropdown over the stored certificates, with a leading "store default"
 *  option (empty value). Expired certificates are flagged in their label. */
function CertSelect({
  value,
  certs,
  ariaLabel,
  onChange,
}: {
  value: string;
  certs: CertListItem[];
  ariaLabel: string;
  onChange: (id: string) => void;
}) {
  const { t } = useI18n();
  return (
    <Select aria-label={ariaLabel} value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="">{t("settings.encDns.certDefaultOption")}</option>
      {certs.map((cert) => (
        <option key={cert.id} value={cert.id}>
          {cert.expired ? `${cert.name} (${t("certs.badgeExpired")})` : cert.name}
        </option>
      ))}
    </Select>
  );
}

/** A copy-to-clipboard button for an endpoint address. */
function CopyButton({ value }: { value: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className={styles.btnGhost}
      data-size="sm"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(value);
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1500);
        } catch {
          // Clipboard blocked (e.g. insecure context): the value is still shown
          // for the user to select and copy by hand.
        }
      }}
    >
      {copied ? <IconCheck /> : <IconCopy />}
      {copied ? t("settings.encDns.copied") : t("settings.encDns.copy")}
    </button>
  );
}

/** The encrypted client-DNS section: DoT/DoH toggles, the hostname and
 *  certificate source, and copy-ready endpoint addresses. Backed by the
 *  `/api/tls` endpoints rather than the shared settings store, so it fetches
 *  and saves its own state. */
function EncryptedDnsSection() {
  const { t } = useI18n();
  const [status, setStatus] = useState<TlsStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [hostnameDraft, setHostnameDraft] = useState("");
  const certs = useCertList();
  // Set when the user tries to switch an endpoint on without a hostname: the
  // field is highlighted and focused, and the switch stays off until one is set.
  const [needsHostname, setNeedsHostname] = useState(false);
  const hostnameRef = useRef<HTMLInputElement>(null);
  const hostErrId = useId();

  useEffect(() => {
    let cancelled = false;
    api
      .tls()
      .then((loaded) => {
        if (cancelled) return;
        setStatus(loaded);
        setHostnameDraft(loaded.hostname);
      })
      .catch(() => {
        if (!cancelled) setError(t("settings.encDns.saveError"));
      });
    return () => {
      cancelled = true;
    };
    // Loaded once on mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function patch(partial: Partial<TlsSettings>) {
    if (!status) return;
    const next: TlsSettings = {
      dotEnabled: status.dotEnabled,
      dohEnabled: status.dohEnabled,
      hostname: status.hostname,
      dotCertId: status.dotCertId,
      dohCertId: status.dohCertId,
      ...partial,
    };
    setError(null);
    try {
      const updated = await api.saveTls(next);
      setStatus(updated);
      setHostnameDraft(updated.hostname);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : t("settings.encDns.saveError"));
    }
  }

  // Enabling DoT/DoH needs a hostname: without one we refuse the switch, ask for
  // a hostname and focus the field. Turning off is always allowed.
  function toggleFeature(field: "dotEnabled" | "dohEnabled", on: boolean) {
    if (!status) return;
    if (!on) {
      setNeedsHostname(false);
      patch(field === "dotEnabled" ? { dotEnabled: false } : { dohEnabled: false });
      return;
    }
    const effectiveHostname = hostnameDraft.trim() || status.hostname.trim();
    if (!effectiveHostname) {
      setNeedsHostname(true);
      hostnameRef.current?.focus();
      return;
    }
    setNeedsHostname(false);
    const partial: Partial<TlsSettings> = { hostname: effectiveHostname };
    if (field === "dotEnabled") partial.dotEnabled = true;
    else partial.dohEnabled = true;
    patch(partial);
  }

  if (!status) {
    return error ? <Note tone="error">{error}</Note> : null;
  }
  if (!status.available) {
    return <Note tone="warn">{t("settings.encDns.unavailable")}</Note>;
  }

  const hostname = status.hostname.trim();
  const featureActive = status.dotEnabled || status.dohEnabled;
  const dotEndpoint = hostname ? `${hostname}:${status.dotPort}` : "";
  const dohEndpoint = hostname ? `https://${hostname}:${status.dohPort}/dns-query` : "";

  return (
    <>
      <Card>
        {/* Hostname first: certificate and endpoint addresses build on it. */}
        <Row
          label={t("settings.encDns.hostnameLabel")}
          description={t("settings.encDns.hostnameDesc")}
          details={t("settings.encDns.hostnameDetails")}
          control={
            <input
              ref={hostnameRef}
              className={styles.input}
              data-mono
              type="text"
              value={hostnameDraft}
              placeholder={t("settings.encDns.hostnamePlaceholder")}
              aria-label={t("settings.encDns.hostnameLabel")}
              aria-invalid={needsHostname || undefined}
              aria-describedby={needsHostname ? hostErrId : undefined}
              spellCheck={false}
              onChange={(e) => {
                setHostnameDraft(e.target.value);
                if (e.target.value.trim()) setNeedsHostname(false);
              }}
              onBlur={() => {
                const draft = hostnameDraft.trim();
                // Never persist an empty hostname while an endpoint is live.
                if (!draft && featureActive) {
                  setHostnameDraft(status.hostname);
                  return;
                }
                if (draft) setNeedsHostname(false);
                if (draft !== status.hostname) patch({ hostname: draft });
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
              }}
            />
          }
        />
        {needsHostname ? (
          <div id={hostErrId}>
            <Note tone="error">{t("settings.encDns.hostnameRequired")}</Note>
          </div>
        ) : null}
        <Row
          label={t("settings.encDns.dotLabel")}
          description={t("settings.encDns.dotDesc")}
          details={t("settings.encDns.dotDetails")}
          control={
            <Toggle
              label={t("settings.encDns.dotLabel")}
              checked={status.dotEnabled}
              onChange={(v) => toggleFeature("dotEnabled", v)}
            />
          }
        />
        <Row
          label={t("settings.encDns.dohLabel")}
          description={t("settings.encDns.dohDesc")}
          details={t("settings.encDns.dohDetails")}
          control={
            <Toggle
              label={t("settings.encDns.dohLabel")}
              checked={status.dohEnabled}
              onChange={(v) => toggleFeature("dohEnabled", v)}
            />
          }
        />
        {/* Certificate choice only once an endpoint runs; managed on the
            Certificates page. */}
        {featureActive ? (
          <>
            <Row
              label={t("settings.encDns.dotCertLabel")}
              description={t("settings.encDns.certSelectDetails")}
              control={
                certs ? (
                  <CertSelect
                    value={status.dotCertId}
                    certs={certs}
                    ariaLabel={t("settings.encDns.dotCertLabel")}
                    onChange={(id) => patch({ dotCertId: id })}
                  />
                ) : null
              }
            />
            <Row
              label={t("settings.encDns.dohCertLabel")}
              control={
                certs ? (
                  <CertSelect
                    value={status.dohCertId}
                    certs={certs}
                    ariaLabel={t("settings.encDns.dohCertLabel")}
                    onChange={(id) => patch({ dohCertId: id })}
                  />
                ) : null
              }
            />
            <Note>
              <NavLink to="/zertifikate" className={styles.inlineLink}>
                {t("settings.encDns.certManageLink")}
              </NavLink>
            </Note>
          </>
        ) : null}
        {error ? <Note tone="error">{error}</Note> : null}
      </Card>

      {featureActive && hostname ? (
        <div className={styles.subGrp}>
          <h4 className={styles.subTitle}>{t("settings.encDns.endpointsTitle")}</h4>
          <Card>
            <div className={styles.ep}>
              <span className={styles.epLabel}>{t("settings.encDns.dotEndpointLabel")}</span>
              <code className={styles.epCode}>{dotEndpoint}</code>
              <CopyButton value={dotEndpoint} />
            </div>
            <div className={styles.ep}>
              <span className={styles.epLabel}>{t("settings.encDns.dohEndpointLabel")}</span>
              <code className={styles.epCode}>{dohEndpoint}</code>
              <CopyButton value={dohEndpoint} />
            </div>
            <div className={styles.ep}>
              <span className={styles.epLabel}>{t("settings.encDns.iosProfileLabel")}</span>
              <span className={styles.epCode} />
              <a className={styles.btnGhost} data-size="sm" href="/api/tls/profile/ios">
                {t("settings.encDns.iosProfileDownload")}
              </a>
            </div>
            <Note>{t("settings.encDns.iosProfileHint")}</Note>
          </Card>
        </div>
      ) : null}
    </>
  );
}

/* ---------- Module web server ---------- */

/** The shared listener on ports 80 and 443: this node's address, its certificate
 *  and the switch for an own reverse proxy in front of it. */
function PortalSection() {
  const { t } = useI18n();
  const { settings, update } = useDraftSettings();
  const certs = useCertList();
  const portal = settings.portal;

  function set<K extends keyof PortalSettings>(key: K, value: PortalSettings[K]) {
    update("portal", { ...portal, [key]: value });
  }

  return (
    <>
      <Group title={t("settings.hz.grp.address")}>
        <Card>
          <Row
            label={t("settings.portal.ipv4Label")}
            description={t("settings.portal.ipv4Desc")}
            details={t("settings.portal.ipv4Details")}
            control={
              <input
                className={styles.input}
                data-mono
                type="text"
                aria-label={t("settings.portal.ipv4Label")}
                value={portal.serverIpv4}
                placeholder="192.168.20.2"
                spellCheck={false}
                onChange={(e) => set("serverIpv4", e.target.value.trim())}
              />
            }
          />
          <Row
            label={t("settings.portal.ipv6Label")}
            description={t("settings.portal.ipv6Desc")}
            details={t("settings.portal.ipv6Details")}
            control={
              <input
                className={styles.input}
                data-mono
                type="text"
                aria-label={t("settings.portal.ipv6Label")}
                value={portal.serverIpv6}
                placeholder="fd00::2"
                spellCheck={false}
                onChange={(e) => set("serverIpv6", e.target.value.trim())}
              />
            }
          />
        </Card>
      </Group>

      <Group title={t("settings.portal.grp.tls")}>
        <Card>
          <Row
            label={t("settings.portal.proxyLabel")}
            description={t("settings.portal.proxyDesc")}
            details={t("settings.portal.proxyDetails")}
            control={
              <Toggle
                label={t("settings.portal.proxyLabel")}
                checked={portal.behindReverseProxy}
                onChange={(v) => set("behindReverseProxy", v)}
              />
            }
          />
          {portal.behindReverseProxy ? (
            <Note>{t("settings.portal.proxyNote")}</Note>
          ) : (
            <Row
              label={t("settings.portal.certLabel")}
              description={t("settings.portal.certDesc")}
              details={t("settings.portal.certDetails")}
              control={
                certs ? (
                  <CertSelect
                    value={portal.certId ?? ""}
                    certs={certs}
                    ariaLabel={t("settings.portal.certLabel")}
                    onChange={(id) => set("certId", id === "" ? null : id)}
                  />
                ) : null
              }
            />
          )}
          <Note>{t("settings.portal.portsHint")}</Note>
        </Card>
      </Group>
    </>
  );
}

/* ---------- Notifications ---------- */

/** The webhook shapes offered in the format dropdown, in listed order. Each maps
 *  to a `settings.notifications.format.<format>` label key. */
const WEBHOOK_FORMATS: WebhookFormat[] = ["generic", "ntfy", "slack", "discord", "telegram"];

/** The encryption choices of a mail method, in listed order. */
const MAIL_SECURITIES: MailSecurity[] = ["starttls", "tls", "none"];

/** The providers offered in the picker, in listed order. `custom` sits last and
 *  leaves every field to the user, which covers every other provider and a mail
 *  server on the user's own network. */
const MAIL_PROVIDERS: MailProvider[] = [
  "gmail",
  "gmx",
  "webde",
  "outlook",
  "proton",
  "mailbox",
  "posteo",
  "custom",
];

/** Providers that need something done once before they accept a login (an app
 *  password, a switch in the account, a submission token). Each name maps to a
 *  `settings.notifications.mail.hint.<provider>` key; the others need none. */
const PROVIDERS_WITH_HINT: MailProvider[] = [
  "gmail",
  "gmx",
  "webde",
  "outlook",
  "proton",
  "mailbox",
  "custom",
];

/** A fresh method of either kind, with an id of the same shape the server
 *  assigns, so the one the dashboard shows is the one that gets saved. */
function newMethod(kind: MethodKind): NotificationMethod {
  const bytes = new Uint8Array(6);
  crypto.getRandomValues(bytes);
  const id = `m-${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")}`;
  return {
    id,
    enabled: true,
    label: "",
    kind,
    webhook: { format: "generic", url: "", telegramChatId: "" },
    mail: {
      provider: "custom",
      host: "",
      port: 587,
      security: "starttls",
      auth: "password",
      user: "",
      password: "",
      from: "",
      fromName: "JustDNS",
      to: [],
      subjectPrefix: "[JustDNS]",
    },
  };
}

function NotificationsSection() {
  const { t } = useI18n();
  const { settings, update, pending } = useDraftSettings();
  const n = settings.notifications;
  const methods = useMemo(() => n.methods ?? [], [n.methods]);
  const unsaved = pending.has("notifications");
  const [providers, setProviders] = useState<MailProviderInfo[]>([]);
  const [adding, setAdding] = useState(false);
  const [openId, setOpenId] = useState<string | null>(null);

  // The provider table comes from the server, so the dashboard fills in host,
  // port and encryption from the same source the sender reads.
  useEffect(() => {
    let live = true;
    api
      .mailProviders()
      .then((list) => {
        if (live) setProviders(list);
      })
      .catch(() => {
        // An older server has no provider table; the fields stay free.
      });
    return () => {
      live = false;
    };
  }, []);

  function set<K extends keyof NotificationSettings>(key: K, value: NotificationSettings[K]) {
    update("notifications", { ...n, [key]: value });
  }

  function setMethods(next: NotificationMethod[]) {
    set("methods", next);
  }

  function addMethod(kind: MethodKind) {
    const method = newMethod(kind);
    setAdding(false);
    setOpenId(method.id);
    setMethods([...methods, method]);
  }

  const activeCount = methods.filter((m) => m.enabled).length;

  return (
    <>
      <Group title={t("settings.hz.grp.channel")}>
        <Card>
          <Row
            label={t("settings.notifications.enabledLabel")}
            description={t("settings.notifications.enabledDesc")}
            details={t("settings.notifications.enabledDetails")}
            control={
              <Toggle
                label={t("settings.notifications.enabledLabel")}
                checked={n.enabled}
                onChange={(v) => set("enabled", v)}
              />
            }
          />
        </Card>
      </Group>

      {n.enabled ? (
        <Group
          title={t("settings.notifications.methodsTitle")}
          description={t("settings.notifications.methodsDesc")}
        >
          {methods.length === 0 ? (
            <Card>
              <Row
                wide
                label={t("settings.notifications.methodsEmptyLabel")}
                description={t("settings.notifications.methodsEmptyDesc")}
                control={<span className={styles.hintLine}>{t("settings.notifications.methodsEmptyHint")}</span>}
              />
            </Card>
          ) : null}

          {methods.map((method) => (
            <MethodCard
              key={method.id}
              method={method}
              providers={providers}
              unsaved={unsaved}
              open={openId === method.id}
              onOpen={() => setOpenId(openId === method.id ? null : method.id)}
              onChange={(next) => setMethods(methods.map((m) => (m.id === method.id ? next : m)))}
              onRemove={() => setMethods(methods.filter((m) => m.id !== method.id))}
            />
          ))}

          {adding ? (
            <Card>
              <Row
                label={t("settings.notifications.addWebhookLabel")}
                description={t("settings.notifications.addWebhookDesc")}
                control={
                  <button
                    type="button"
                    className={styles.btnGhost}
                    data-size="sm"
                    onClick={() => addMethod("webhook")}
                  >
                    {t("settings.notifications.addPick")}
                  </button>
                }
              />
              <Row
                label={t("settings.notifications.addMailLabel")}
                description={t("settings.notifications.addMailDesc")}
                control={
                  <button
                    type="button"
                    className={styles.btnGhost}
                    data-size="sm"
                    onClick={() => addMethod("mail")}
                  >
                    {t("settings.notifications.addPick")}
                  </button>
                }
              />
            </Card>
          ) : null}

          <button
            type="button"
            className={styles.addMethod}
            onClick={() => setAdding(!adding)}
            aria-expanded={adding}
          >
            {adding ? <IconX /> : <IconPlus />}
            {adding ? t("settings.notifications.addCancel") : t("settings.notifications.addButton")}
          </button>

          {activeCount === 0 && methods.length > 0 ? (
            <Note tone="warn">{t("settings.notifications.noneActive")}</Note>
          ) : null}
        </Group>
      ) : null}

      {n.enabled ? (
        <>
          <Group title={t("settings.hz.grp.events")}>
            <Card>
              <Row
                label={t("settings.notifications.onNodeDownLabel")}
                description={t("settings.notifications.onNodeDownDesc")}
                control={
                  <Toggle
                    label={t("settings.notifications.onNodeDownLabel")}
                    checked={n.onNodeDown}
                    onChange={(v) => set("onNodeDown", v)}
                  />
                }
              />
              <Row
                label={t("settings.notifications.onSyncOutageLabel")}
                description={t("settings.notifications.onSyncOutageDesc")}
                control={
                  <Toggle
                    label={t("settings.notifications.onSyncOutageLabel")}
                    checked={n.onSyncOutage ?? true}
                    onChange={(v) => set("onSyncOutage", v)}
                  />
                }
              />
              {(n.onSyncOutage ?? true) ? (
                <Row
                  label={t("settings.notifications.syncOutageMinutesLabel")}
                  description={t("settings.notifications.syncOutageMinutesDesc")}
                  control={
                    <ClampedNumber
                      min={1}
                      max={1440}
                      label={t("settings.notifications.syncOutageMinutesLabel")}
                      value={n.syncOutageMinutes ?? 15}
                      onCommit={(v) => set("syncOutageMinutes", v)}
                    />
                  }
                />
              ) : null}
              <Row
                label={t("settings.notifications.onUpdateLabel")}
                description={t("settings.notifications.onUpdateDesc")}
                control={
                  <Toggle
                    label={t("settings.notifications.onUpdateLabel")}
                    checked={n.onUpdate}
                    onChange={(v) => set("onUpdate", v)}
                  />
                }
              />
              <Row
                label={t("settings.notifications.onCertExpiryLabel")}
                description={t("settings.notifications.onCertExpiryDesc")}
                control={
                  <Toggle
                    label={t("settings.notifications.onCertExpiryLabel")}
                    checked={n.onCertExpiry}
                    onChange={(v) => set("onCertExpiry", v)}
                  />
                }
              />
              {n.onCertExpiry ? (
                <Row
                  label={t("settings.notifications.certDaysLabel")}
                  description={t("settings.notifications.certDaysDesc")}
                  control={
                    <input
                      className={styles.input}
                      data-num
                      type="number"
                      min={1}
                      max={90}
                      aria-label={t("settings.notifications.certDaysLabel")}
                      value={n.certExpiryDays}
                      onChange={(e) =>
                        set("certExpiryDays", Math.max(1, Math.min(90, Number(e.target.value) || 1)))
                      }
                    />
                  }
                />
              ) : null}
              <Row
                label={t("settings.notifications.onSpikeLabel")}
                description={t("settings.notifications.onSpikeDesc")}
                details={t("settings.notifications.onSpikeDetails")}
                control={
                  <Toggle
                    label={t("settings.notifications.onSpikeLabel")}
                    checked={n.onDeviceSpike}
                    onChange={(v) => set("onDeviceSpike", v)}
                  />
                }
              />
              {n.onDeviceSpike ? (
                <>
                  <Row
                    label={t("settings.notifications.spikeThresholdLabel")}
                    description={t("settings.notifications.spikeThresholdDesc")}
                    control={
                      <input
                        className={styles.input}
                        data-num
                        type="number"
                        min={1}
                        aria-label={t("settings.notifications.spikeThresholdLabel")}
                        value={n.spikeBlockedThreshold}
                        onChange={(e) =>
                          set("spikeBlockedThreshold", Math.max(1, Number(e.target.value) || 1))
                        }
                      />
                    }
                  />
                  <Row
                    label={t("settings.notifications.spikeWindowLabel")}
                    description={t("settings.notifications.spikeWindowDesc")}
                    control={
                      <input
                        className={styles.input}
                        data-num
                        type="number"
                        min={1}
                        max={1440}
                        aria-label={t("settings.notifications.spikeWindowLabel")}
                        value={n.spikeWindowMins}
                        onChange={(e) =>
                          set("spikeWindowMins", Math.max(1, Math.min(1440, Number(e.target.value) || 1)))
                        }
                      />
                    }
                  />
                </>
              ) : null}
              <Row
                label={t("settings.notifications.onWatchedGeoLabel")}
                description={t("settings.notifications.onWatchedGeoDesc")}
                details={t("settings.notifications.onWatchedGeoDetails")}
                control={
                  <Toggle
                    label={t("settings.notifications.onWatchedGeoLabel")}
                    checked={n.onWatchedGeo ?? false}
                    onChange={(v) => set("onWatchedGeo", v)}
                  />
                }
              />
            </Card>
          </Group>

        </>
      ) : null}
    </>
  );
}

/** One notification method: a head line that opens it, its own switch, its own
 *  test and its own delete. Both halves of the method are kept, so switching the
 *  kind back and forth never loses what was typed. */
function MethodCard({
  method,
  providers,
  unsaved,
  open,
  onOpen,
  onChange,
  onRemove,
}: {
  method: NotificationMethod;
  providers: MailProviderInfo[];
  unsaved: boolean;
  open: boolean;
  onOpen: () => void;
  onChange: (next: NotificationMethod) => void;
  onRemove: () => void;
}) {
  const { t } = useI18n();
  const [testState, setTestState] = useState<"idle" | "busy" | "done" | "error">("idle");
  const [testError, setTestError] = useState<string | null>(null);
  const [recipient, setRecipient] = useState("");
  const [confirmRemove, setConfirmRemove] = useState(false);
  const isMail = method.kind === "mail";
  const isTelegram = method.webhook.format === "telegram";

  function patchWebhook(change: Partial<NotificationMethod["webhook"]>) {
    onChange({ ...method, webhook: { ...method.webhook, ...change } });
  }

  function patchMail(change: Partial<NotificationMethod["mail"]>) {
    onChange({ ...method, mail: { ...method.mail, ...change } });
  }

  // Picking a provider fills in what that provider needs; `custom` leaves the
  // fields as they are so a half-typed server is not wiped.
  function pickProvider(provider: MailProvider) {
    const known = providers.find((p) => p.id === provider);
    if (!known || provider === "custom") {
      patchMail({ provider });
      return;
    }
    patchMail({
      provider,
      host: known.host,
      port: known.port,
      security: known.security,
      auth: "password",
    });
  }

  function addRecipient() {
    const address = recipient.trim();
    if (address === "" || method.mail.to.includes(address)) {
      setRecipient("");
      return;
    }
    patchMail({ to: [...method.mail.to, address] });
    setRecipient("");
  }

  async function sendTest() {
    setTestState("busy");
    setTestError(null);
    try {
      const results = await api.notificationsTest(method.id);
      const mine = results.find((r) => r.id === method.id) ?? results[0];
      if (mine && !mine.ok) {
        setTestError(mine.error);
        setTestState("error");
        return;
      }
      setTestState("done");
      window.setTimeout(() => setTestState("idle"), 3000);
    } catch (err) {
      setTestError(err instanceof ApiError ? err.message : String(err));
      setTestState("error");
    }
  }

  // The line under the name: what this method actually delivers to.
  const target = isMail
    ? [method.mail.user || method.mail.host, t("settings.notifications.recipientCount", { n: method.mail.to.length })]
        .filter(Boolean)
        .join(" · ")
    : t(`settings.notifications.format.${method.webhook.format}` as MessageKey);
  const title =
    method.label.trim() !== ""
      ? method.label.trim()
      : t(isMail ? "settings.notifications.kindMail" : "settings.notifications.kindWebhook");

  return (
    <Card>
      <div className={styles.methodHead} data-off={!method.enabled || undefined}>
        <button
          type="button"
          className={styles.methodOpen}
          onClick={onOpen}
          aria-expanded={open}
        >
          <span className={styles.methodTitle}>{title}</span>
          <span className={styles.methodSub}>{target}</span>
        </button>
        {testState === "done" ? <Status tone="ok">{t("settings.notifications.testDone")}</Status> : null}
        {testState === "error" ? (
          <Status tone="error">
            {t("settings.notifications.testError")}
            {testError ? `: ${testError}` : ""}
          </Status>
        ) : null}
        <Toggle
          label={title}
          checked={method.enabled}
          onChange={(v) => onChange({ ...method, enabled: v })}
        />
      </div>

      {open ? (
        <>
          <Row
            label={t("settings.notifications.labelLabel")}
            description={t("settings.notifications.labelDesc")}
            control={
              <input
                className={styles.input}
                type="text"
                value={method.label}
                placeholder={t(
                  isMail ? "settings.notifications.kindMail" : "settings.notifications.kindWebhook",
                )}
                aria-label={t("settings.notifications.labelLabel")}
                onChange={(e) => onChange({ ...method, label: e.target.value })}
              />
            }
          />

          {isMail ? (
            <>
              <Row
                label={t("settings.notifications.mail.providerLabel")}
                description={t("settings.notifications.mail.providerDesc")}
                control={
                  <Select
                    aria-label={t("settings.notifications.mail.providerLabel")}
                    value={method.mail.provider}
                    onChange={(e) => pickProvider(e.target.value as MailProvider)}
                  >
                    {MAIL_PROVIDERS.map((provider) => (
                      <option key={provider} value={provider}>
                        {t(`settings.notifications.mail.provider.${provider}` as MessageKey)}
                      </option>
                    ))}
                  </Select>
                }
              />
              {PROVIDERS_WITH_HINT.includes(method.mail.provider) ? (
                <Note tone={method.mail.provider === "outlook" ? "warn" : "info"}>
                  {t(`settings.notifications.mail.hint.${method.mail.provider}` as MessageKey)}
                </Note>
              ) : null}
              <Row
                label={t("settings.notifications.mail.hostLabel")}
                description={t("settings.notifications.mail.hostDesc")}
                control={
                  <input
                    className={styles.input}
                    data-mono
                    type="text"
                    spellCheck={false}
                    autoComplete="off"
                    value={method.mail.host}
                    placeholder="smtp.example.net"
                    aria-label={t("settings.notifications.mail.hostLabel")}
                    onChange={(e) => patchMail({ host: e.target.value })}
                  />
                }
              />
              <Row
                label={t("settings.notifications.mail.portLabel")}
                description={t("settings.notifications.mail.portDesc")}
                control={
                  <ClampedNumber
                    min={1}
                    max={65535}
                    label={t("settings.notifications.mail.portLabel")}
                    value={method.mail.port}
                    onCommit={(v) => patchMail({ port: v })}
                  />
                }
              />
              <Row
                label={t("settings.notifications.mail.securityLabel")}
                description={t("settings.notifications.mail.securityDesc")}
                control={
                  <Select
                    aria-label={t("settings.notifications.mail.securityLabel")}
                    value={method.mail.security}
                    onChange={(e) => patchMail({ security: e.target.value as MailSecurity })}
                  >
                    {MAIL_SECURITIES.map((security) => (
                      <option key={security} value={security}>
                        {t(`settings.notifications.mail.security.${security}` as MessageKey)}
                      </option>
                    ))}
                  </Select>
                }
              />
              <Row
                label={t("settings.notifications.mail.authLabel")}
                description={t("settings.notifications.mail.authDesc")}
                control={
                  <Toggle
                    label={t("settings.notifications.mail.authLabel")}
                    checked={method.mail.auth === "password"}
                    onChange={(v) => patchMail({ auth: v ? "password" : "none" })}
                  />
                }
              />
              {method.mail.auth === "password" ? (
                <>
                  <Row
                    label={t("settings.notifications.mail.userLabel")}
                    description={t("settings.notifications.mail.userDesc")}
                    control={
                      <input
                        className={styles.input}
                        data-mono
                        type="text"
                        spellCheck={false}
                        autoComplete="off"
                        value={method.mail.user}
                        aria-label={t("settings.notifications.mail.userLabel")}
                        onChange={(e) => patchMail({ user: e.target.value })}
                      />
                    }
                  />
                  <Row
                    label={t("settings.notifications.mail.passwordLabel")}
                    description={t("settings.notifications.mail.passwordDesc")}
                    control={
                      <input
                        className={styles.input}
                        data-mono
                        type="password"
                        autoComplete="off"
                        value={method.mail.password}
                        placeholder={t("settings.notifications.secretKept")}
                        aria-label={t("settings.notifications.mail.passwordLabel")}
                        onChange={(e) => patchMail({ password: e.target.value })}
                      />
                    }
                  />
                </>
              ) : null}
              <Row
                label={t("settings.notifications.mail.fromLabel")}
                description={t("settings.notifications.mail.fromDesc")}
                control={
                  <input
                    className={styles.input}
                    data-mono
                    type="text"
                    spellCheck={false}
                    autoComplete="off"
                    value={method.mail.from}
                    placeholder={method.mail.user}
                    aria-label={t("settings.notifications.mail.fromLabel")}
                    onChange={(e) => patchMail({ from: e.target.value })}
                  />
                }
              />
              <Row
                label={t("settings.notifications.mail.fromNameLabel")}
                description={t("settings.notifications.mail.fromNameDesc")}
                control={
                  <input
                    className={styles.input}
                    type="text"
                    value={method.mail.fromName}
                    aria-label={t("settings.notifications.mail.fromNameLabel")}
                    onChange={(e) => patchMail({ fromName: e.target.value })}
                  />
                }
              />
              <Row
                wide
                label={t("settings.notifications.mail.toLabel")}
                description={t("settings.notifications.mail.toDesc")}
                control={
                  <div className={styles.stack}>
                    <div className={styles.chips}>
                      {method.mail.to.map((address) => (
                        <span key={address} className={styles.chip}>
                          {address}
                          <button
                            type="button"
                            className={styles.chipRemove}
                            aria-label={t("settings.notifications.mail.toRemove", { address })}
                            onClick={() =>
                              patchMail({ to: method.mail.to.filter((a) => a !== address) })
                            }
                          >
                            <IconX />
                          </button>
                        </span>
                      ))}
                    </div>
                    <div className={styles.actionStart}>
                      <input
                        className={styles.input}
                        data-mono
                        type="email"
                        spellCheck={false}
                        autoComplete="off"
                        value={recipient}
                        placeholder="name@example.net"
                        aria-label={t("settings.notifications.mail.toLabel")}
                        onChange={(e) => setRecipient(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            addRecipient();
                          }
                        }}
                      />
                      <button
                        type="button"
                        className={styles.btnGhost}
                        data-size="sm"
                        onClick={addRecipient}
                        disabled={recipient.trim() === ""}
                      >
                        <IconPlus />
                        {t("settings.notifications.mail.toAdd")}
                      </button>
                    </div>
                  </div>
                }
              />
              <Row
                label={t("settings.notifications.mail.subjectLabel")}
                description={t("settings.notifications.mail.subjectDesc")}
                control={
                  <input
                    className={styles.input}
                    data-mono
                    type="text"
                    value={method.mail.subjectPrefix}
                    aria-label={t("settings.notifications.mail.subjectLabel")}
                    onChange={(e) => patchMail({ subjectPrefix: e.target.value })}
                  />
                }
              />
            </>
          ) : (
            <>
              <Row
                label={t("settings.notifications.formatLabel")}
                description={t("settings.notifications.formatDesc")}
                details={t("settings.notifications.formatDetails")}
                control={
                  <Select
                    aria-label={t("settings.notifications.formatLabel")}
                    value={method.webhook.format}
                    onChange={(e) => patchWebhook({ format: e.target.value as WebhookFormat })}
                  >
                    {WEBHOOK_FORMATS.map((f) => (
                      <option key={f} value={f}>
                        {t(`settings.notifications.format.${f}` as MessageKey)}
                      </option>
                    ))}
                  </Select>
                }
              />
              <Row
                label={
                  isTelegram
                    ? t("settings.notifications.tokenLabel")
                    : t("settings.notifications.urlLabel")
                }
                description={
                  isTelegram
                    ? t("settings.notifications.tokenDesc")
                    : t("settings.notifications.urlDesc")
                }
                details={
                  isTelegram
                    ? t("settings.notifications.tokenDetails")
                    : t("settings.notifications.urlDetails")
                }
                control={
                  <input
                    className={styles.input}
                    data-mono
                    // Webhook URLs often carry a secret token: masked like a password.
                    type="password"
                    autoComplete="off"
                    placeholder={t("settings.notifications.secretKept")}
                    aria-label={
                      isTelegram
                        ? t("settings.notifications.tokenLabel")
                        : t("settings.notifications.urlLabel")
                    }
                    value={method.webhook.url}
                    onChange={(e) => patchWebhook({ url: e.target.value })}
                  />
                }
              />
              {isTelegram ? (
                <Row
                  label={t("settings.notifications.chatIdLabel")}
                  description={t("settings.notifications.chatIdDesc")}
                  control={
                    <input
                      className={styles.input}
                      data-mono
                      type="text"
                      autoComplete="off"
                      aria-label={t("settings.notifications.chatIdLabel")}
                      value={method.webhook.telegramChatId}
                      onChange={(e) => patchWebhook({ telegramChatId: e.target.value })}
                    />
                  }
                />
              ) : null}
            </>
          )}

          <Row
            label={t("settings.notifications.testButton")}
            description={
              unsaved ? t("settings.hz.notifySaveFirst") : t("settings.notifications.testHint")
            }
            control={
              <div className={styles.action}>
                <button
                  type="button"
                  className={styles.btnDanger}
                  data-size="sm"
                  onClick={() => setConfirmRemove(true)}
                >
                  <IconTrash />
                  {t("settings.notifications.removeMethod")}
                </button>
                <button
                  type="button"
                  className={styles.btnGhost}
                  data-size="sm"
                  data-busy={testState === "busy" || undefined}
                  onClick={sendTest}
                  disabled={testState === "busy" || unsaved}
                >
                  {testState === "busy"
                    ? t("settings.notifications.testBusy")
                    : t("settings.notifications.testButton")}
                </button>
              </div>
            }
          />
        </>
      ) : null}

      {confirmRemove ? (
        <ConfirmDialog
          title={t("settings.notifications.removeConfirmTitle")}
          body={t("settings.notifications.removeConfirmBody", { name: title })}
          confirmLabel={t("settings.notifications.removeMethod")}
          cancelLabel={t("settings.backupRestoreCancel")}
          onConfirm={() => {
            setConfirmRemove(false);
            onRemove();
          }}
          onCancel={() => setConfirmRemove(false)}
        />
      ) : null}
    </Card>
  );
}

/* ---------- Metrics ---------- */

/** The Prometheus metrics token. `/metrics` stays off until a bearer token is
 *  set; generate or type one, copy it into the scrape config, clear to turn the
 *  endpoint off. Write-only secret in the encrypted config. */
function MetricsSection() {
  const { t } = useI18n();
  const { settings, update } = useDraftSettings();
  const token = settings.metricsToken;
  const enabled = token.trim() !== "";
  const [copied, setCopied] = useState(false);

  function generate() {
    const bytes = new Uint8Array(32);
    crypto.getRandomValues(bytes);
    const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
    update("metricsToken", hex);
    setCopied(false);
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(token);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard refused: the token stays on screen to copy by hand.
    }
  }

  return (
    <Row
      wide
      label={t("settings.metrics.label")}
      description={t("settings.metrics.desc")}
      details={t("settings.metrics.details")}
      control={
        <div className={styles.stack}>
          <span className={styles.fieldLabel} data-on={enabled || undefined}>
            <IconLock />
            {enabled ? t("settings.metrics.on") : t("settings.metrics.off")}
          </span>
          <input
            type="text"
            className={styles.input}
            data-mono
            value={token}
            spellCheck={false}
            autoComplete="off"
            placeholder={t("settings.metrics.placeholder")}
            aria-label={t("settings.metrics.label")}
            onChange={(event) => update("metricsToken", event.target.value.trim())}
          />
          <div className={styles.actionStart}>
            <button type="button" className={styles.btnGhost} data-size="sm" onClick={generate}>
              {t("settings.metrics.generate")}
            </button>
            {enabled ? (
              <button type="button" className={styles.btnGhost} data-size="sm" onClick={copy}>
                {copied ? <IconCheck /> : <IconCopy />}
                {copied ? t("settings.metrics.copied") : t("settings.metrics.copy")}
              </button>
            ) : null}
            {enabled ? (
              <button
                type="button"
                className={styles.btnDanger}
                data-size="sm"
                onClick={() => update("metricsToken", "")}
              >
                {t("settings.metrics.clear")}
              </button>
            ) : null}
          </div>
          <span className={styles.fieldHint}>{t("settings.metrics.pathHint")}</span>
        </div>
      }
    />
  );
}

/* ---------- Modules ---------- */

/** One module line: icon, name, what it does, state, link, switch. */
function ModuleRow({
  icon,
  name,
  desc,
  on,
  chip,
  to,
  onToggle,
}: {
  icon: ReactNode;
  name: string;
  desc: string;
  on: boolean;
  chip?: string | null;
  to: string;
  onToggle: (next: boolean) => void;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.mod} data-on={on || undefined}>
      <span className={styles.modIcon} aria-hidden="true">
        {icon}
      </span>
      <div className={styles.modText}>
        <span className={styles.optLabel}>{name}</span>
        <span className={styles.optDesc}>{desc}</span>
        <span className={styles.modFoot}>
          <span className={styles.modState}>
            <i aria-hidden="true" />
            {on ? t("settings.module.stateOn") : t("settings.module.stateOff")}
          </span>
          {on && chip ? <span className={styles.tag}>{chip}</span> : null}
          {on ? (
            <NavLink to={to} className={styles.inlineLink}>
              {t("settings.module.open")}
            </NavLink>
          ) : null}
        </span>
      </div>
      <Toggle label={name} checked={on} onChange={onToggle} />
    </div>
  );
}

/** The Conditional Forwarding module: switch, active-rule count, link. */
function ForwardingModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const on = modules.conditionalForwarding?.enabled ?? false;
  const [active, setActive] = useState<number | null>(null);

  useEffect(() => {
    if (!on) return;
    const controller = new AbortController();
    api
      .forwarding(controller.signal)
      .then((view) => setActive(view.rules.filter((rule) => rule.enabled).length))
      .catch(() => setActive(null));
    return () => controller.abort();
  }, [on]);

  return (
    <ModuleRow
      icon={ICONS.forwarding}
      name={t("settings.module.forwarding.name")}
      desc={t("settings.module.forwarding.desc")}
      on={on}
      to="/conditional-forwarding"
      chip={
        active === null
          ? null
          : active === 1
            ? t("settings.module.forwarding.rulesOne")
            : t("settings.module.forwarding.rules", { n: active })
      }
      onToggle={(v) => onChange({ ...modules, conditionalForwarding: { enabled: v } })}
    />
  );
}

/** The JustHome module: switch, portal count, link. */
function JustHomeModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const available = useJustHomeAvailable() === true;
  const on = modules.justHome?.enabled ?? false;
  const [portals, setPortals] = useState<number | null>(null);

  useEffect(() => {
    if (!available || !on) return;
    const controller = new AbortController();
    api
      .home(controller.signal)
      .then((view) => setPortals(view.portals.length))
      .catch(() => setPortals(null));
    return () => controller.abort();
  }, [available, on]);

  if (!available) return null;

  return (
    <ModuleRow
      icon={ICONS.justhome}
      name={t("settings.module.home.name")}
      desc={t("settings.module.home.desc")}
      on={on}
      to="/justhome"
      chip={
        portals === null
          ? null
          : portals === 1
            ? t("settings.module.home.portalsOne")
            : t("settings.module.home.portals", { n: portals })
      }
      onToggle={(v) => onChange({ ...modules, justHome: { enabled: v } })}
    />
  );
}

/** The JustPort module: switch, entry count, link. */
function JustPortModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const on = modules.justPort?.enabled ?? false;
  const [entries, setEntries] = useState<number | null>(null);

  useEffect(() => {
    if (!on) return;
    const controller = new AbortController();
    api
      .justPort(controller.signal)
      .then((view) => setEntries(view.entries.length))
      .catch(() => setEntries(null));
    return () => controller.abort();
  }, [on]);

  return (
    <ModuleRow
      icon={ICONS.justport}
      name={t("settings.module.port.name")}
      desc={t("settings.module.port.desc")}
      on={on}
      to="/justport"
      chip={
        entries === null
          ? null
          : entries === 1
            ? t("settings.module.port.entriesOne")
            : t("settings.module.port.entries", { n: entries })
      }
      onToggle={(v) => onChange({ ...modules, justPort: { enabled: v } })}
    />
  );
}

/** The JustZone module: switch, zone count, link. */
function JustZoneModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const on = modules.justZone?.enabled ?? false;
  const [zones, setZones] = useState<number | null>(null);

  useEffect(() => {
    if (!on) return;
    const controller = new AbortController();
    api
      .justZone(controller.signal)
      .then((view) => setZones(view.zones.length))
      .catch(() => setZones(null));
    return () => controller.abort();
  }, [on]);

  return (
    <ModuleRow
      icon={ICONS.justzone}
      name={t("settings.module.zone.name")}
      desc={t("settings.module.zone.desc")}
      on={on}
      to="/justzone"
      chip={
        zones === null
          ? null
          : zones === 1
            ? t("settings.module.zone.zonesOne")
            : t("settings.module.zone.zones", { n: zones })
      }
      onToggle={(v) => onChange({ ...modules, justZone: { enabled: v } })}
    />
  );
}

/** The JustACME module: switch, certificate count, link. */
function JustAcmeModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const on = modules.justAcme?.enabled ?? false;
  const [orders, setOrders] = useState<number | null>(null);

  useEffect(() => {
    if (!on) return;
    const controller = new AbortController();
    api
      .acme(controller.signal)
      .then((view) => setOrders(view.orders.length))
      .catch(() => setOrders(null));
    return () => controller.abort();
  }, [on]);

  return (
    <ModuleRow
      icon={ICONS.justacme}
      name={t("settings.module.acme.name")}
      desc={t("settings.module.acme.desc")}
      on={on}
      to="/justacme"
      chip={
        orders === null
          ? null
          : orders === 1
            ? t("settings.module.acme.certsOne")
            : t("settings.module.acme.certs", { n: orders })
      }
      onToggle={(v) => onChange({ ...modules, justAcme: { enabled: v } })}
    />
  );
}

/** The JustConnect module: switch, link. */
function JustConnectModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const current = modules.justConnect ?? { enabled: false };
  return (
    <ModuleRow
      icon={ICONS.justconnect}
      name={t("settings.module.connect.name")}
      desc={t("settings.module.connect.desc")}
      on={current.enabled}
      to="/justconnect"
      chip={null}
      onToggle={(v) => onChange({ ...modules, justConnect: { ...current, enabled: v } })}
    />
  );
}

/** Alle Module mit Schalter. */
function JustDhcpModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const current = modules.justDhcp ?? { enabled: false };
  return (
    <ModuleRow
      icon={ICONS.justdhcp}
      name={t("settings.module.dhcp.name")}
      desc={t("settings.module.dhcp.desc")}
      on={current.enabled}
      to="/justdhcp"
      chip="Beta"
      onToggle={(v) => onChange({ ...modules, justDhcp: { ...current, enabled: v } })}
    />
  );
}

function JustSpeedModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const current = modules.justSpeed ?? { enabled: false, consentGiven: false };
  return (
    <ModuleRow
      icon={ICONS.justspeed}
      name={t("settings.module.speed.name")}
      desc={t("settings.module.speed.desc")}
      on={current.enabled}
      to="/justspeed"
      onToggle={(v) => onChange({ ...modules, justSpeed: { ...current, enabled: v } })}
    />
  );
}

function JustGeoModuleTile({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  const current = modules.justGeo ?? { enabled: false, blockedCountries: [], allowCountries: [], allowAsns: [] };
  return (
    <ModuleRow
      icon={ICONS.justgeo}
      name={t("settings.module.justgeo.name")}
      desc={t("settings.module.justgeo.desc")}
      on={current.enabled}
      to="/justgeo"
      onToggle={(v) => onChange({ ...modules, justGeo: { ...current, enabled: v } })}
    />
  );
}

function ModulesList({
  modules,
  onChange,
}: {
  modules: ModulesSettings;
  onChange: (next: ModulesSettings) => void;
}) {
  const { t } = useI18n();
  return (
    <Group title={t("settings.hz.grp.modules")}>
      <Card>
        <ModuleRow
          icon={ICONS.privacy}
          name={t("settings.module.privacy.name")}
          desc={t("settings.module.privacy.desc")}
          on={modules.privacy.enabled}
          to="/privatsphaere"
          onToggle={(v) => onChange({ ...modules, privacy: { ...modules.privacy, enabled: v } })}
        />
        <ForwardingModuleTile modules={modules} onChange={onChange} />
        <JustGeoModuleTile modules={modules} onChange={onChange} />
        <JustHomeModuleTile modules={modules} onChange={onChange} />
        <JustPortModuleTile modules={modules} onChange={onChange} />
        <JustZoneModuleTile modules={modules} onChange={onChange} />
        <JustConnectModuleTile modules={modules} onChange={onChange} />
        <JustAcmeModuleTile modules={modules} onChange={onChange} />
        <JustDhcpModuleTile modules={modules} onChange={onChange} />
        <JustSpeedModuleTile modules={modules} onChange={onChange} />
      </Card>
    </Group>
  );
}

/** Reiter Module > Uebersicht: Schalter speichern sofort. */
export function ModulesPage() {
  const { t } = useI18n();
  const { settings, update, saveState } = useSettings();
  const modules: ModulesSettings = settings.modules ?? DEFAULT_MODULES;
  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <h1 className={styles.title}>{t("modules.title")}</h1>
        <p className={styles.lede}>{t("settings.moduleDesc")}</p>
      </header>
      <div className={styles.modulesPage}>
        {saveState === "failed" && (
          <p className={styles.modulesFailed} role="alert">
            {t("settings.hz.saveFailed")}
          </p>
        )}
        <WriteGuard>
          <ModulesList modules={modules} onChange={(next) => update("modules", next)} />
        </WriteGuard>
      </div>
    </div>
  );
}

/* ---------- Save bar and toasts ---------- */

interface Toast {
  id: number;
  text: string;
  error?: boolean;
}

function SaveBar({
  count,
  busy,
  onDiscard,
  onSave,
}: {
  count: number;
  busy: boolean;
  onDiscard: () => void;
  onSave: () => void;
}) {
  const { t } = useI18n();
  return createPortal(
    <div className={styles.savebar} role="region" aria-label={t("settings.hz.unsavedAria")}>
      <span className={styles.savebarText} aria-live="polite">
        <i aria-hidden="true" />
        {count === 1 ? t("settings.hz.unsavedOne") : t("settings.hz.unsavedMany", { n: count })}
      </span>
      <button type="button" className={styles.btnGhost} data-size="sm" onClick={onDiscard} disabled={busy}>
        {t("settings.hz.discard")}
      </button>
      <button
        type="button"
        className={styles.btn}
        data-size="sm"
        onClick={onSave}
        disabled={busy}
        aria-busy={busy || undefined}
      >
        {busy ? t("settings.hz.saving") : t("settings.hz.save")}
      </button>
    </div>,
    document.body,
  );
}

function Toasts({ toasts, onClose }: { toasts: Toast[]; onClose: (id: number) => void }) {
  const { t } = useI18n();
  return createPortal(
    <div className={styles.toasts} role="status" aria-live="polite">
      {toasts.map((toast) => (
        <div key={toast.id} className={toast.error ? `${styles.toast} ${styles.toastError}` : styles.toast}>
          {toast.error ? <IconX /> : <IconCheck />}
          <span>{toast.text}</span>
          <button
            type="button"
            className={styles.toastClose}
            aria-label={t("settings.hz.closeToast")}
            onClick={() => onClose(toast.id)}
          >
            <IconX />
          </button>
        </div>
      ))}
    </div>,
    document.body,
  );
}

/* ---------- Page ---------- */

export function Settings() {
  const { t } = useI18n();
  const store = useSettings();
  const storeUpdate = store.update;
  const [selected, setSelected] = useState(
    () => window.location.hash.replace(/^#/, "") || "schutz",
  );
  // Alte Links auf die Kategorie Module: jetzt eigener Reiter.
  const navigate = useNavigate();
  // Kategorie und URL-Hash im Gleichschritt
  useEffect(() => {
    if (selected === "module") {
      navigate("/module", { replace: true });
      return;
    }
    const current = window.location.hash.replace(/^#/, "");
    if (current === selected || (!current && selected === "schutz")) return;
    window.history.replaceState(window.history.state, "", `#${selected}`);
  }, [selected, navigate]);
  useEffect(() => {
    const onHash = () => {
      const next = window.location.hash.replace(/^#/, "");
      if (next) setSelected(next);
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);
  const [query, setQuery] = useState("");
  const [nodes, setNodes] = useState<number | null>(null);
  const { username } = useAuth();
  const [draft, setDraft] = useState<Draft>(() => (parked.user === username ? parked.draft : {}));
  const originRef = useRef<Draft>(parked.user === username ? parked.origin : {});
  // Remount key: local section state resets after a discard.
  const [epoch, setEpoch] = useState(0);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const navRef = useRef<HTMLElement>(null);

  const baseRef = useRef(store.settings);
  baseRef.current = store.settings;
  const draftRef = useRef(draft);
  draftRef.current = draft;
  // Failed save waiting for the store retry.
  const retryRef = useRef<Draft | null>(null);

  // Cluster size for the lede; admin-only endpoint, others get the plain line.
  useEffect(() => {
    const controller = new AbortController();
    api
      .haStatus(controller.signal)
      .then((status) =>
        setNodes(status.enabled && status.peers.length > 0 ? status.peers.length + 1 : null),
      )
      .catch(() => {});
    return () => controller.abort();
  }, []);

  // Keep unsaved edits across in-app navigation.
  useEffect(
    () => () => {
      parked = { user: username, draft: draftRef.current, origin: originRef.current };
    },
    [username],
  );

  const update = useCallback<DraftValue["update"]>(
    (key, value) => {
      if (key === "expertMode") {
        storeUpdate(key, value);
        return;
      }
      // Failed save still queued for this key: replace the queued value.
      const retry = retryRef.current;
      if (retry && key in retry) {
        storeUpdate(key, value);
        (retry as Record<string, unknown>)[key] = value;
        setDraft((prev) => ({ ...prev, [key]: value }));
        return;
      }
      if (!(key in originRef.current)) {
        (originRef.current as Record<string, unknown>)[key] = baseRef.current[key];
      }
      setDraft((prev) => {
        const next = { ...prev };
        if (diffCount(value, baseRef.current[key]) === 0) delete next[key];
        else (next as Record<string, unknown>)[key] = value;
        return next;
      });
    },
    [storeUpdate],
  );

  const settings = useMemo(() => ({ ...store.settings, ...draft }), [store.settings, draft]);

  // Diff against server-confirmed values: a failed save keeps counting.
  const savedBase = store.saved as Partial<SettingsState>;
  const pendingKeys = useMemo(() => {
    const keys = new Set<SettingsKey>();
    for (const key of Object.keys(draft) as SettingsKey[]) {
      if (diffCount(draft[key], savedBase[key]) > 0) keys.add(key);
    }
    return keys;
  }, [draft, savedBase]);

  const changeCount = useMemo(() => {
    let n = 0;
    for (const key of pendingKeys) n += diffCount(draft[key], savedBase[key]);
    return n;
  }, [pendingKeys, draft, savedBase]);

  const pushToast = useCallback((text: string, error = false) => {
    const id = Date.now() + Math.random();
    setToasts((prev) => [...prev.slice(-2), { id, text, error }]);
    window.setTimeout(
      () => setToasts((prev) => prev.filter((toast) => toast.id !== id)),
      error ? 6000 : 3600,
    );
  }, []);

  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const flushNow = store.flushNow;

  // Drop draft keys the server now holds, unless edited again meanwhile.
  const settle = useCallback((sent: Draft) => {
    setDraft((prev) => {
      const next = { ...prev };
      for (const key of Object.keys(sent) as SettingsKey[]) {
        if (next[key] === sent[key]) delete next[key];
      }
      return next;
    });
    for (const key of Object.keys(sent)) delete (originRef.current as Record<string, unknown>)[key];
    // Page left mid-save: keep the other parked edits.
    const keep = { ...parked.draft };
    const keepOrigin = { ...parked.origin };
    for (const key of Object.keys(sent) as SettingsKey[]) {
      if (keep[key] === sent[key]) {
        delete keep[key];
        delete keepOrigin[key];
      }
    }
    parked = { user: parked.user, draft: keep, origin: keepOrigin };
  }, []);

  const savedToast = useCallback(
    () => pushToast(nodes ? t("settings.hz.savedCluster", { n: nodes }) : t("settings.hz.saved")),
    [pushToast, nodes, t],
  );

  const save = useCallback(async () => {
    if (savingRef.current || pendingKeys.size === 0) return;
    const sent: Draft = {};
    for (const key of pendingKeys) {
      const value = mergeEdited(baseRef.current[key], originRef.current[key], draftRef.current[key]);
      storeUpdate(key, value as never);
      (sent as Record<string, unknown>)[key] = draftRef.current[key];
    }
    savingRef.current = true;
    setSaving(true);
    const ok = await flushNow();
    savingRef.current = false;
    setSaving(false);
    if (ok) {
      retryRef.current = null;
      settle(sent);
      savedToast();
    } else {
      // Draft stays, store keeps retrying in the background.
      retryRef.current = sent;
      pushToast(t("settings.hz.saveFailed"), true);
    }
  }, [pendingKeys, storeUpdate, flushNow, settle, savedToast, pushToast, t]);

  // Background retry went through.
  useEffect(() => {
    if (store.saveState !== "idle" || !retryRef.current || savingRef.current) return;
    const sent = retryRef.current;
    retryRef.current = null;
    settle(sent);
    savedToast();
  }, [store.saveState, settle, savedToast]);

  const savedRef = useRef(savedBase);
  savedRef.current = savedBase;
  const discard = useCallback(() => {
    // Failed save still queued: queue the confirmed values instead.
    if (retryRef.current) {
      for (const key of Object.keys(retryRef.current) as SettingsKey[]) {
        storeUpdate(key, savedRef.current[key] as never);
      }
      retryRef.current = null;
    }
    setDraft({});
    originRef.current = {};
    parked = { user: null, draft: {}, origin: {} };
    setEpoch((e) => e + 1);
    pushToast(t("settings.hz.discarded"));
  }, [pushToast, t, storeUpdate]);

  // No automatic reload onto a new release while edits are open.
  useEffect(() => {
    holdAppUpdate("settings", changeCount > 0);
    return () => holdAppUpdate("settings", false);
  }, [changeCount]);

  // Ctrl/Cmd+S saves; closing the tab with edits asks first.
  useEffect(() => {
    if (changeCount === 0) return;
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void save();
      }
    };
    const onUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
      event.returnValue = "";
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("beforeunload", onUnload);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("beforeunload", onUnload);
    };
  }, [changeCount, save]);

  const draftValue = useMemo<DraftValue>(
    () => ({ settings, update, pending: pendingKeys }),
    [settings, update, pendingKeys],
  );

  const categories = useMemo<CategoryMeta[]>(() => {
    const base: CategoryMeta[] = [
      { id: "schutz", titleKey: "settings.cat.schutz", group: "allgemein", keywordKey: "settings.cat.schutz.kw" },
      { id: "portal", titleKey: "settings.cat.portal", group: "allgemein", keywordKey: "settings.cat.portal.kw" },
      // Backup and alerts stay visible outside expert mode: headline actions.
      {
        id: "sicherung",
        titleKey: "settings.cat.sicherung",
        group: "allgemein",
        keywordKey: "settings.cat.sicherung.kw",
      },
      {
        id: "benachrichtigungen",
        titleKey: "settings.cat.benachrichtigungen",
        group: "allgemein",
        keywordKey: "settings.cat.benachrichtigungen.kw",
      },
      // Upstream hosts the speed profile, so it stays outside expert mode.
      { id: "upstream", titleKey: "settings.cat.upstream", group: "dns", keywordKey: "settings.cat.upstream.kw" },
    ];
    if (settings.expertMode) {
      base.push(
        {
          id: "verschluesselung",
          titleKey: "settings.cat.verschluesselung",
          group: "dns",
          keywordKey: "settings.cat.verschluesselung.kw",
        },
        { id: "netzwerk", titleKey: "settings.cat.netzwerk", group: "dns", keywordKey: "settings.cat.netzwerk.kw" },
        { id: "cache", titleKey: "settings.cat.cache", group: "dns", keywordKey: "settings.cat.cache.kw" },
        { id: "protokoll", titleKey: "settings.cat.protokoll", group: "dns", keywordKey: "settings.cat.protokoll.kw" },
      );
    }
    return base;
  }, [settings.expertMode]);

  // Hidden category (expert mode off): fall back to the first one. The search
  // only filters the rail, the open pane stays put.
  const active = categories.some((c) => c.id === selected) ? selected : categories[0].id;

  // Every term must appear in a category's title or keyword list.
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matches = categories.filter((category) => {
    if (terms.length === 0) return true;
    const haystack = `${t(category.titleKey)} ${t(category.keywordKey)}`.toLowerCase();
    return terms.every((term) => haystack.includes(term));
  });

  // Phone: keep the active segment in view inside the horizontal strip.
  useEffect(() => {
    const nav = navRef.current;
    if (!nav || nav.scrollWidth <= nav.clientWidth) return;
    const button = nav.querySelector<HTMLElement>("[aria-current]");
    if (!button) return;
    const left = button.offsetLeft - (nav.clientWidth - button.offsetWidth) / 2;
    nav.scrollTo({ left: Math.max(0, left), behavior: "smooth" });
  }, [active]);

  const s = settings;

  return (
    <DraftContext.Provider value={draftValue}>
      <div className={styles.page} data-dirty={changeCount > 0 || undefined}>
        <header className={styles.head}>
          <h1 className={styles.title}>{t("settings.title")}</h1>
          <p className={styles.lede}>
            {nodes
              ? t("settings.hz.ledeCluster", { n: nodes })
                  .split(String(nodes))
                  .flatMap((part, i) => (i === 0 ? [part] : [<b key={i}>{nodes}</b>, part]))
              : t("settings.hz.ledeSingle")}
          </p>
        </header>

        <div className={styles.layout}>
          <aside className={styles.rail}>
            <div className={styles.search}>
              <span className={styles.searchIcon}>
                <IconSearch />
              </span>
              <input
                type="search"
                className={styles.searchInput}
                value={query}
                placeholder={t("settings.search.placeholder")}
                aria-label={t("settings.search.aria")}
                autoComplete="off"
                spellCheck={false}
                onChange={(e) => setQuery(e.target.value)}
              />
              {query ? (
                <button
                  type="button"
                  className={styles.searchClear}
                  aria-label={t("settings.search.clear")}
                  onClick={() => setQuery("")}
                >
                  <IconX />
                </button>
              ) : null}
            </div>

            <nav ref={navRef} className={styles.subnav} aria-label={t("settings.categoriesAria")}>
              {SETTINGS_GROUPS.map((group) => {
                const inGroup = matches.filter((category) => category.group === group);
                if (inGroup.length === 0) return null;
                const groupLabelId = `settings-group-${group}`;
                return (
                  <div key={group} className={styles.subnavGroup} role="group" aria-labelledby={groupLabelId}>
                    <span id={groupLabelId} className={styles.subnavLabel}>
                      {t(`settings.group.${group}` as MessageKey)}
                    </span>
                    {inGroup.map((category) => {
                      const dirtyHere =
                        (category.id === "schutz" &&
                          ["instanceName", "timezone", "safeSearch", "uncloakCname", "blockResponse"].some((k) =>
                            pendingKeys.has(k as SettingsKey),
                          )) ||
                        (category.id === "portal" && pendingKeys.has("portal")) ||
                        (category.id === "benachrichtigungen" && pendingKeys.has("notifications")) ||
                        (category.id === "upstream" &&
                          [
                            "customUpstreamsEnabled",
                            "customUpstreams",
                            "speedProfile",
                            "upstreamMode",
                            "recursiveEnabled",
                            "recursiveFallback",
                          ].some((k) =>
                            pendingKeys.has(k as SettingsKey),
                          )) ||
                        (category.id === "verschluesselung" && pendingKeys.has("encryptUpstream")) ||
                        (category.id === "cache" && (pendingKeys.has("blockTtlSecs") || pendingKeys.has("cacheSizeMb"))) ||
                        (category.id === "netzwerk" && (pendingKeys.has("ipv6") || pendingKeys.has("metricsToken") || pendingKeys.has("privateClientsOnly") || pendingKeys.has("listenIpv6"))) ||
                        (category.id === "protokoll" &&
                          ["queryLog", "logRetentionDays", "activeWindowSecs"].some((k) => pendingKeys.has(k as SettingsKey)));
                      return (
                        <button
                          key={category.id}
                          type="button"
                          className={styles.subnavItem}
                          aria-current={active === category.id || undefined}
                          onClick={() => {
                            setSelected(category.id);
                            setQuery("");
                          }}
                        >
                          {t(category.titleKey)}
                          {dirtyHere ? <i className={styles.dirtyDot} aria-hidden="true" /> : null}
                        </button>
                      );
                    })}
                  </div>
                );
              })}
              {terms.length > 0 && matches.length === 0 ? (
                <p className={styles.subnavEmpty}>{t("settings.search.empty", { q: query.trim() })}</p>
              ) : null}
            </nav>

            <div className={styles.expert}>
              <span className={styles.optLabel}>
                {t("settings.expertMode")}
                <InfoHint label={t("settings.expertMode")} text={t("settings.expertModeDesc")} />
              </span>
              <Toggle
                label={t("settings.expertMode")}
                checked={s.expertMode}
                onChange={(v) => update("expertMode", v)}
              />
            </div>
          </aside>

          <WriteGuard>
            <div className={styles.pane} key={`${active}-${epoch}`}>
              {active === "schutz" && (
                <Category id="schutz" title={t("settings.cat.schutz")} description={t("settings.schutzDesc")}>
                  <Group title={t("settings.hz.grp.instance")}>
                    <Card>
                      <Row
                        label={t("settings.instanceNameLabel")}
                        description={t("settings.instanceNameDesc")}
                        details={t("settings.instanceNameDetails")}
                        control={
                          <input
                            className={styles.input}
                            type="text"
                            aria-label={t("settings.instanceNameLabel")}
                            value={s.instanceName}
                            placeholder="JustDNS"
                            onChange={(e) => update("instanceName", e.target.value)}
                          />
                        }
                      />
                      <Row
                        label={t("settings.timezoneLabel")}
                        description={t("settings.timezoneDesc")}
                        details={t("settings.timezoneDetails")}
                        control={
                          <>
                            <input
                              className={styles.input}
                              data-mono
                              type="text"
                              list="justdns-timezones"
                              aria-label={t("settings.timezoneLabel")}
                              value={s.timezone}
                              placeholder="UTC"
                              autoComplete="off"
                              spellCheck={false}
                              onChange={(e) => update("timezone", e.target.value.trim() || "UTC")}
                            />
                            <datalist id="justdns-timezones">
                              {COMMON_TIMEZONES.map((zone) => (
                                <option key={zone} value={zone} />
                              ))}
                            </datalist>
                          </>
                        }
                      />
                    </Card>
                  </Group>

                  <Group title={t("settings.hz.grp.filters")}>
                    <Card>
                      <Row
                        label={t("settings.safeSearchLabel")}
                        description={t("settings.safeSearchDesc")}
                        details={t("settings.safeSearchDetails")}
                        control={
                          <Toggle
                            label={t("settings.safeSearchLabel")}
                            checked={s.safeSearch}
                            onChange={(v) => update("safeSearch", v)}
                          />
                        }
                      />
                      <Row
                        label={t("settings.uncloakLabel")}
                        description={t("settings.uncloakDesc")}
                        details={t("settings.uncloakDetails")}
                        control={
                          <Toggle
                            label={t("settings.uncloakLabel")}
                            checked={s.uncloakCname}
                            onChange={(v) => update("uncloakCname", v)}
                          />
                        }
                      />
                    </Card>
                  </Group>

                  <Group title={t("settings.blockResponseLabel")} hint={t("settings.blockResponseDetails")}>
                    <Choice<BlockResponse>
                      label={t("settings.blockResponseLabel")}
                      value={s.blockResponse}
                      onChange={(v) => update("blockResponse", v)}
                      options={BLOCK_RESPONSES.map((opt) => ({
                        value: opt,
                        title: t(`settings.blockResponse.${opt}` as MessageKey),
                        desc: t(`settings.blockResponse.${opt}Desc` as MessageKey),
                      }))}
                    />
                  </Group>
                </Category>
              )}

              {active === "benachrichtigungen" && (
                <Category
                  id="benachrichtigungen"
                  title={t("settings.cat.benachrichtigungen")}
                  description={t("settings.notifications.desc")}
                >
                  <NotificationsSection />
                </Category>
              )}

              {active === "upstream" && (
                <Category id="upstream" title={t("settings.cat.upstream")} description={t("settings.upstreamDesc")}>
                  <Group title={t("settings.recursive.group")} description={t("settings.recursive.groupDesc")}>
                    <Card>
                      <Row
                        label={t("settings.recursive.label")}
                        description={t("settings.recursive.desc")}
                        details={t("settings.recursive.details")}
                        control={
                          <Toggle
                            label={t("settings.recursive.label")}
                            checked={s.recursiveEnabled}
                            onChange={(v) => update("recursiveEnabled", v)}
                          />
                        }
                      />
                      <Row
                        label={t("settings.recursive.fallbackLabel")}
                        description={t("settings.recursive.fallbackDesc")}
                        details={t("settings.recursive.fallbackDetails")}
                        disabled={!s.recursiveEnabled}
                        control={
                          <Toggle
                            label={t("settings.recursive.fallbackLabel")}
                            checked={s.recursiveFallback}
                            disabled={!s.recursiveEnabled}
                            onChange={(v) => update("recursiveFallback", v)}
                          />
                        }
                      />
                      {s.recursiveEnabled ? <Note tone="warn">{t("settings.recursive.note")}</Note> : null}
                    </Card>
                  </Group>

                  <Group
                    title={t("settings.hz.grp.source")}
                    description={t("settings.hz.grp.sourceDesc")}
                    hint={t("settings.customDetails")}
                  >
                    <Choice<"profile" | "custom">
                      label={t("settings.hz.grp.source")}
                      value={s.customUpstreamsEnabled ? "custom" : "profile"}
                      onChange={(v) => update("customUpstreamsEnabled", v === "custom")}
                      options={[
                        {
                          value: "profile",
                          title: t("settings.hz.source.profile"),
                          desc: t("settings.hz.source.profileDesc"),
                        },
                        { value: "custom", title: t("settings.customLabel"), desc: t("settings.customDesc") },
                      ]}
                    />
                  </Group>

                  {!s.customUpstreamsEnabled ? (
                    <Group title={t("settings.profileLabel")} hint={t("settings.profileDetails")}>
                      <Choice<SpeedProfile>
                        label={t("settings.profileLabel")}
                        value={s.speedProfile}
                        onChange={(v) => update("speedProfile", v)}
                        options={PROFILES.map((profile) => ({
                          value: profile,
                          title: t(`settings.profile.${profile}` as MessageKey),
                          desc: t(`settings.profile.${profile}Desc` as MessageKey),
                        }))}
                      />
                    </Group>
                  ) : null}

                  <Group
                    title={t("settings.hz.grp.servers")}
                    description={
                      s.recursiveEnabled
                        ? s.recursiveFallback
                          ? t("settings.recursive.serversFallback")
                          : t("settings.recursive.serversUnused")
                        : s.customUpstreamsEnabled
                          ? t("settings.hz.grp.serversCustomDesc")
                          : t("settings.hz.grp.serversProfileDesc")
                    }
                  >
                    {s.customUpstreamsEnabled ? <CustomUpstreamsEditor /> : <ProfileResolvers />}
                  </Group>

                  {s.expertMode ? (
                    <Group title={t("settings.hz.grp.advanced")}>
                      <Card>
                        <Row
                          disabled={s.recursiveEnabled}
                          label={t("settings.modeLabel")}
                          description={t("settings.modeDesc")}
                          details={t("settings.modeDetails")}
                          control={
                            <Select
                              aria-label={t("settings.modeLabel")}
                              value={s.upstreamMode}
                              disabled={s.recursiveEnabled}
                              onChange={(e) => update("upstreamMode", e.target.value as UpstreamMode)}
                            >
                              {UPSTREAM_MODES.map((mode) => (
                                <option key={mode} value={mode}>
                                  {t(`settings.mode.${mode}` as MessageKey)}
                                </option>
                              ))}
                            </Select>
                          }
                        />
                        {s.recursiveEnabled ? <Note>{t("settings.recursive.modeIgnored")}</Note> : null}
                      </Card>
                    </Group>
                  ) : null}
                </Category>
              )}

              {active === "verschluesselung" && (
                <Category
                  id="verschluesselung"
                  title={t("settings.cat.verschluesselung")}
                  description={t("settings.enc.desc")}
                >
                  {/* Incoming: devices reach JustDNS over DoT/DoH. */}
                  <Group title={t("settings.enc.clientGroup")} description={t("settings.encDns.desc")} instant>
                    <EncryptedDnsSection />
                  </Group>
                  {/* Outgoing: JustDNS encrypts its queries upstream. */}
                  <Group title={t("settings.enc.upstreamGroup")} description={t("settings.encryptionDesc")}>
                    <Card>
                      <Row
                        label={t("settings.encryptLabel")}
                        description={t("settings.encryptDesc")}
                        details={t("settings.encryptDetails")}
                        control={
                          <Toggle
                            label={t("settings.encryptLabel")}
                            checked={s.encryptUpstream}
                            onChange={(v) => update("encryptUpstream", v)}
                          />
                        }
                      />
                      {s.recursiveEnabled ? (
                        <Note>
                          {t(
                            s.recursiveFallback
                              ? "settings.recursive.encryptHint"
                              : "settings.recursive.encryptHintUnused",
                          )}
                        </Note>
                      ) : null}
                    </Card>
                  </Group>
                </Category>
              )}

              {active === "portal" && (
                <Category id="portal" title={t("settings.cat.portal")} description={t("settings.portal.desc")}>
                  <PortalSection />
                </Category>
              )}

              {active === "netzwerk" && (
                <Category id="netzwerk" title={t("settings.cat.netzwerk")} description={t("settings.networkDesc")}>
                  <Group title={t("settings.hz.grp.access")}>
                    <Card>
                      <Row
                        label={t("settings.privateClientsLabel")}
                        description={t("settings.privateClientsDesc")}
                        details={t("settings.privateClientsDetails")}
                        control={
                          <Toggle
                            label={t("settings.privateClientsLabel")}
                            checked={s.privateClientsOnly ?? false}
                            onChange={(v) => update("privateClientsOnly", v)}
                          />
                        }
                      />
                      <Row
                        label={t("settings.listenIpv6Label")}
                        description={t("settings.listenIpv6Desc")}
                        details={t("settings.listenIpv6Details")}
                        control={
                          <Toggle
                            label={t("settings.listenIpv6Label")}
                            checked={s.listenIpv6 ?? false}
                            onChange={(v) => update("listenIpv6", v)}
                          />
                        }
                      />
                    </Card>
                  </Group>
                  <Group title={t("settings.hz.grp.protocols")}>
                    <Card>
                      <Row
                        label={t("settings.ipv6Label")}
                        description={t("settings.ipv6Desc")}
                        details={t("settings.ipv6Details")}
                        control={
                          <Toggle label={t("settings.ipv6Label")} checked={s.ipv6} onChange={(v) => update("ipv6", v)} />
                        }
                      />
                    </Card>
                  </Group>
                  <Group title={t("settings.hz.grp.metrics")}>
                    <Card>
                      <MetricsSection />
                    </Card>
                  </Group>
                </Category>
              )}

              {active === "cache" && (
                <Category id="cache" title={t("settings.cat.cache")} description={t("settings.cacheDesc")}>
                  <Group title={t("settings.hz.grp.blockAnswers")}>
                    <Card>
                      <Row
                        label={t("settings.blockTtlLabel")}
                        description={t("settings.blockTtlDesc")}
                        details={t("settings.blockTtlDetails")}
                        control={
                          <label className={styles.number}>
                            <input
                              className={styles.input}
                              data-num
                              type="number"
                              min={0}
                              max={3600}
                              value={s.blockTtlSecs}
                              onChange={(e) =>
                                update("blockTtlSecs", Math.min(3600, Math.max(0, Math.round(Number(e.target.value) || 0))))
                              }
                              aria-label={t("settings.blockTtlAria")}
                            />
                            <span>{t("settings.blockTtlUnit")}</span>
                          </label>
                        }
                      />
                    </Card>
                  </Group>
                  <Group title={t("settings.hz.grp.cacheSize")}>
                    <Card>
                      <Row
                        label={t("settings.cacheSizeMbLabel")}
                        description={t("settings.cacheSizeMbDesc")}
                        details={t("settings.cacheSizeMbDetails")}
                        control={
                          <label className={styles.number}>
                            <input
                              className={styles.input}
                              data-num
                              type="number"
                              min={8}
                              max={1024}
                              value={s.cacheSizeMb ?? 64}
                              onChange={(e) =>
                                update("cacheSizeMb", Math.min(1024, Math.max(8, Math.round(Number(e.target.value) || 64))))
                              }
                              aria-label={t("settings.cacheSizeMbAria")}
                            />
                            <span>MB</span>
                          </label>
                        }
                      />
                    </Card>
                  </Group>
                  <Group title={t("settings.hz.grp.maintenance")}>
                    <Card>
                      <Row
                        label={t("settings.clearCacheLabel")}
                        description={t("settings.clearCacheDesc")}
                        details={t("settings.clearCacheDetails")}
                        control={<ClearCacheButton />}
                      />
                    </Card>
                  </Group>
                </Category>
              )}

              {active === "sicherung" && (
                <Category id="sicherung" title={t("settings.cat.sicherung")} description={t("settings.backupDesc")}>
                  <Group title={t("settings.hz.grp.manual")}>
                    <Card>
                      <BackupSection />
                    </Card>
                  </Group>
                  <Group title={t("settings.autoBackupLabel")} instant>
                    <AutoBackupSection />
                  </Group>
                </Category>
              )}

              {active === "protokoll" && (
                <Category id="protokoll" title={t("settings.cat.protokoll")} description={t("settings.logDesc")}>
                  <Group title={t("settings.hz.grp.storage")}>
                    <Card>
                      <Row
                        label={t("settings.queryLogLabel")}
                        description={t("settings.queryLogDesc")}
                        details={t("settings.queryLogDetails")}
                        control={
                          <Toggle
                            label={t("settings.queryLogLabel")}
                            checked={s.queryLog}
                            onChange={(v) => update("queryLog", v)}
                          />
                        }
                      />
                      <Row
                        label={t("settings.retentionLabel")}
                        description={t("settings.retentionDesc")}
                        details={t("settings.retentionDetails")}
                        disabled={!s.queryLog}
                        control={
                          <label className={styles.number}>
                            <input
                              className={styles.input}
                              data-num
                              type="number"
                              min={1}
                              max={365}
                              value={s.logRetentionDays}
                              disabled={!s.queryLog}
                              onChange={(e) => update("logRetentionDays", Number(e.target.value))}
                              aria-label={t("settings.retentionAria")}
                            />
                            <span>{t("settings.retentionUnit")}</span>
                          </label>
                        }
                      />
                      <Row
                        label={t("settings.activeWindowLabel")}
                        description={t("settings.activeWindowDesc")}
                        details={t("settings.activeWindowDetails")}
                        control={
                          <label className={styles.number}>
                            <input
                              className={styles.input}
                              data-num
                              type="number"
                              min={1}
                              max={1440}
                              value={Math.max(1, Math.round(s.activeWindowSecs / 60))}
                              onChange={(e) =>
                                update("activeWindowSecs", Math.max(1, Number(e.target.value)) * 60)
                              }
                              aria-label={t("settings.activeWindowAria")}
                            />
                            <span>{t("settings.activeWindowUnit")}</span>
                          </label>
                        }
                      />
                    </Card>
                  </Group>
                </Category>
              )}
            </div>
          </WriteGuard>
        </div>

        {changeCount > 0 ? <SaveBar count={changeCount} busy={saving} onDiscard={discard} onSave={() => void save()} /> : null}
        {toasts.length > 0 ? (
          <Toasts toasts={toasts} onClose={(id) => setToasts((prev) => prev.filter((x) => x.id !== id))} />
        ) : null}
      </div>
    </DraftContext.Provider>
  );
}
