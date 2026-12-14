import { useState, type FormEvent, type ReactNode } from "react";

import {
  ImportDoneStep,
  ImportPreviewStep,
  ImportSourceStep,
  useImportFlow,
} from "../components/ImportFlow";
import { ApiError, api, type SpeedProfile } from "../lib/api";
import { bytesToBase64, looksEncrypted } from "../lib/backupFile";
import { LANGS, useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import authStyles from "./Auth.module.css";
import { AuthError, AuthFrame } from "./Login";
import styles from "./Wizard.module.css";

/// Mirrored from the server's own check so a too-short password is caught here.
const MIN_PASSWORD = 8;

/// The upstream profiles, reusing the settings page's choice.
const PROFILES: SpeedProfile[] = ["privacy", "balanced", "speed"];

/// How long to keep query-log entries, in days.
const RETENTIONS = [7, 30, 90, 365];

/// Which way the user starts: a fresh guided setup, or restoring a backup file.
type Mode = "fresh" | "restore" | "import";

const BETA_MODES = new Set<Mode>(["import"]);

const MODE_ICONS: Record<Mode, ReactNode> = {
  fresh: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z" />
      <path d="M19 16v4M17 18h4" />
    </svg>
  ),
  import: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M12 3v10" />
      <path d="M8.5 9.5L12 13l3.5-3.5" />
      <path d="M4.5 15v3a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-3" />
    </svg>
  ),
  restore: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
      <path d="M14 3v5h5M12 18v-6M9 15l3-3 3 3" />
    </svg>
  ),
};

/// The wizard's steps depend on the chosen mode. The first screen is always the
/// mode choice; both modes then create the admin account (a restore needs a
/// signed-in admin, who keeps this login). A fresh setup walks the upstream/finish steps; a restore only needs
/// the backup file. No protection step: only configured lists block, and without a
/// list every name resolves.
const STEPS_BY_MODE: Record<Mode, readonly string[]> = {
  fresh: ["mode", "account", "upstream", "finish"],
  restore: ["mode", "account", "restore"],
  // Die Uebernahme braucht ein angemeldetes Administratorkonto, darum erst das
  // Konto, dann Quelle, Vorschau und Fertig.
  import: ["mode", "account", "importSource", "importPreview", "importDone"],
};

export function SetupWizard() {
  const { t, lang, setLang } = useI18n();
  const { completeSetup } = useAuth();
  const flow = useImportFlow();

  const [mode, setMode] = useState<Mode | null>(null);
  const [step, setStep] = useState(0);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [instanceName, setInstanceName] = useState("");
  const [speedProfile, setSpeedProfile] = useState<SpeedProfile>("balanced");
  const [retention, setRetention] = useState(7);
  const [backupFile, setBackupFile] = useState<File | null>(null);
  const [backupPassword, setBackupPassword] = useState("");

  // Once the admin exists its credentials cannot change, so the fields lock and
  // a second setup call is skipped if the user steps back and forward again.
  const [accountCreated, setAccountCreated] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Before a mode is picked only the first screen exists; afterwards the steps
  // follow the chosen branch.
  const steps = mode ? STEPS_BY_MODE[mode] : (["mode"] as const);
  const stepName = steps[step];
  const isLast = step === steps.length - 1;

  function chooseMode(next: Mode) {
    setMode(next);
    setError(null);
    setStep(1);
  }

  async function createAccount(): Promise<boolean> {
    if (password.length < MIN_PASSWORD) {
      setError(t("auth.passwordTooShort", { min: MIN_PASSWORD }));
      return false;
    }
    if (password !== confirm) {
      setError(t("auth.passwordsDiffer"));
      return false;
    }
    try {
      await api.setup(username, password);
      setAccountCreated(true);
      return true;
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 409) {
        setError(t("auth.alreadyConfigured"));
      } else {
        setError(t("auth.setupFailed"));
      }
      return false;
    }
  }

  async function applyConfig(): Promise<boolean> {
    try {
      // Start from the stored settings so untouched fields keep their defaults.
      const current = await api.settings();
      await api.saveSettings({
        ...current,
        instanceName: instanceName.trim() || "JustDNS",
        speedProfile,
        logRetentionDays: retention,
      });
      return true;
    } catch {
      setError(t("auth.setupFailed"));
      return false;
    }
  }

  async function restoreBackup(): Promise<boolean> {
    if (!backupFile) {
      setError(t("wizard.restore.invalid"));
      return false;
    }
    let file: string;
    let encrypted: boolean;
    try {
      const bytes = new Uint8Array(await backupFile.arrayBuffer());
      file = bytesToBase64(bytes);
      encrypted = looksEncrypted(bytes);
    } catch {
      setError(t("wizard.restore.invalid"));
      return false;
    }
    if (encrypted && backupPassword === "") {
      setError(t("wizard.restore.passwordRequired"));
      return false;
    }
    try {
      // The admin account was created on the previous step, so this call is
      // authenticated. The server validates the envelope and rejects anything
      // that is not a JustDNS backup with a 400; a wrong password is a 400 too.
      await api.restoreBackup(file, encrypted ? backupPassword : undefined);
      return true;
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 400) {
        setError(encrypted ? t("wizard.restore.wrongPassword") : t("wizard.restore.invalid"));
      } else {
        setError(t("auth.setupFailed"));
      }
      return false;
    }
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    setBusy(true);
    try {
      if (stepName === "account" && !accountCreated) {
        if (!(await createAccount())) return;
      }
      if (stepName === "importSource") {
        if (!(await flow.analyze())) return;
        setStep((s) => s + 1);
        return;
      }
      if (stepName === "importPreview") {
        if (!(await flow.apply())) return;
        setStep((s) => s + 1);
        return;
      }
      if (stepName === "importDone") {
        completeSetup(username); // Flips the gate → dashboard.
        return;
      }
      if (isLast) {
        const done = stepName === "restore" ? await restoreBackup() : await applyConfig();
        if (done) completeSetup(username); // Flips the gate → dashboard.
        return;
      }
      setStep((s) => s + 1);
    } finally {
      setBusy(false);
    }
  }

  const titleKey = `wizard.${stepName}.title` as MessageKey;
  const ledeKey = `wizard.${stepName}.lede` as MessageKey;

  const langSwitch = (
    <div className={styles.langSwitch} role="group" aria-label={t("lang.label")}>
      {LANGS.map((code) => (
        <button
          key={code}
          type="button"
          className={styles.langButton}
          data-active={code === lang || undefined}
          aria-pressed={code === lang}
          onClick={() => setLang(code)}
        >
          {t(`lang.${code}`)}
        </button>
      ))}
    </div>
  );

  return (
    <AuthFrame aside={langSwitch} wide>
        {stepName !== "mode" && (
          <div className={styles.steps}>
            <span className={styles.stepBars} aria-hidden="true">
              {steps.map((name, i) => (
                <span
                  key={name}
                  className={styles.step}
                  data-state={i === step ? "current" : i < step ? "done" : "todo"}
                />
              ))}
            </span>
            <span className={styles.stepName}>
              {t("wizard.stepCounter", { n: step + 1, total: steps.length })}
            </span>
          </div>
        )}
        <div className={authStyles.head} key={stepName}>
          <h1 className={authStyles.title}>{t(titleKey)}</h1>
          <p className={authStyles.lede}>{t(ledeKey)}</p>
        </div>

        <form
          className={`${authStyles.card} ${styles.card}`}
          data-plain={stepName === "mode" || undefined}
          onSubmit={onSubmit}
        >
          {error && <AuthError text={error} />}
          {flow.error && <AuthError text={flow.error} />}

          {stepName === "mode" && (
            <div className={styles.choices} role="group" aria-label={t("wizard.mode.title")}>
              {(["fresh", "restore", "import"] as const).map((option) => (
                <button
                  key={option}
                  type="button"
                  className={styles.choice}
                  data-active={mode === option || undefined}
                  onClick={() => chooseMode(option)}
                >
                  <span className={styles.choiceIcon} aria-hidden="true">
                    {MODE_ICONS[option]}
                  </span>
                  <span className={styles.choiceBody}>
                    <span className={styles.choiceTitle}>
                      {t(`wizard.mode.${option}` as MessageKey)}
                      {BETA_MODES.has(option) && (
                        <span className={styles.betaBadge}>{t("wizard.beta")}</span>
                      )}
                    </span>
                    <span className={styles.choiceText}>
                      {t(`wizard.mode.${option}Desc` as MessageKey)}
                    </span>
                  </span>
                  <svg
                    className={styles.choiceArrow}
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="2"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    aria-hidden="true"
                  >
                    <path d="M9 6l6 6-6 6" />
                  </svg>
                </button>
              ))}
              <p className={styles.choiceHint}>{t("wizard.mode.loginHint")}</p>
            </div>
          )}

          {stepName === "account" && (
            <>
              {mode === "fresh" && (
                <label className={authStyles.field}>
                  <span className={authStyles.label}>{t("wizard.instanceName")}</span>
                  <input
                    className={authStyles.input}
                    type="text"
                    value={instanceName}
                    placeholder="JustDNS"
                    onChange={(e) => setInstanceName(e.target.value)}
                  />
                  <span className={authStyles.hint}>{t("wizard.instanceNameHint")}</span>
                </label>
              )}
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("auth.username")}</span>
                <input
                  className={authStyles.input}
                  type="text"
                  autoComplete="username"
                  autoFocus
                  value={username}
                  disabled={accountCreated}
                  onChange={(e) => setUsername(e.target.value)}
                  required
                />
              </label>
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("auth.password")}</span>
                <input
                  className={authStyles.input}
                  type="password"
                  autoComplete="new-password"
                  value={password}
                  disabled={accountCreated}
                  onChange={(e) => setPassword(e.target.value)}
                  required
                />
                <span className={authStyles.hint}>{t("auth.minChars", { min: MIN_PASSWORD })}</span>
              </label>
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("auth.repeatPassword")}</span>
                <input
                  className={authStyles.input}
                  type="password"
                  autoComplete="new-password"
                  value={confirm}
                  disabled={accountCreated}
                  onChange={(e) => setConfirm(e.target.value)}
                  required
                />
              </label>
            </>
          )}

          {stepName === "restore" && (
            <>
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("wizard.restore.fileLabel")}</span>
                <input
                  className={styles.file}
                  type="file"
                  accept=".jdbak,application/json,.json,application/octet-stream"
                  onChange={(e) => setBackupFile(e.target.files?.[0] ?? null)}
                />
                <span className={authStyles.hint}>{t("wizard.restore.fileHint")}</span>
              </label>
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("wizard.restore.passwordLabel")}</span>
                <input
                  className={authStyles.input}
                  type="password"
                  autoComplete="off"
                  value={backupPassword}
                  placeholder={t("wizard.restore.passwordPlaceholder")}
                  onChange={(e) => setBackupPassword(e.target.value)}
                />
                <span className={authStyles.hint}>{t("wizard.restore.passwordHint")}</span>
              </label>
            </>
          )}

          {stepName === "importSource" && <ImportSourceStep flow={flow} />}
          {stepName === "importPreview" && <ImportPreviewStep flow={flow} />}
          {stepName === "importDone" && <ImportDoneStep flow={flow} />}

          {stepName === "upstream" && (
            <>
              <div className={styles.options} role="group" aria-label={t("wizard.upstream.title")}>
                {PROFILES.map((profile) => (
                  <button
                    key={profile}
                    type="button"
                    className={styles.option}
                    aria-pressed={speedProfile === profile}
                    onClick={() => setSpeedProfile(profile)}
                  >
                    <span className={styles.optionTitle}>{t(`settings.profile.${profile}` as MessageKey)}</span>
                    <span className={styles.optionText}>
                      {t(`settings.profile.${profile}Desc` as MessageKey)}
                    </span>
                  </button>
                ))}
              </div>
            </>
          )}

          {stepName === "finish" && (
            <>
              <label className={authStyles.field}>
                <span className={authStyles.label}>{t("wizard.retentionLabel")}</span>
                <select
                  className={styles.select}
                  value={retention}
                  onChange={(e) => setRetention(Number(e.target.value))}
                >
                  {RETENTIONS.map((days) => (
                    <option key={days} value={days}>
                      {t("wizard.retentionDays", { n: days })}
                    </option>
                  ))}
                </select>
              </label>
              <ul className={styles.summary}>
                <li className={styles.summaryRow}>
                  <span className={styles.summaryLabel}>{t("wizard.summary.name")}</span>
                  <span className={styles.summaryValue}>{instanceName.trim() || "JustDNS"}</span>
                </li>
                <li className={styles.summaryRow}>
                  <span className={styles.summaryLabel}>{t("wizard.summary.upstream")}</span>
                  <span className={styles.summaryValue}>
                    {t(`settings.profile.${speedProfile}` as MessageKey)}
                  </span>
                </li>
                <li className={styles.summaryRow}>
                  <span className={styles.summaryLabel}>{t("wizard.summary.retention")}</span>
                  <span className={styles.summaryValue}>{t("wizard.retentionDays", { n: retention })}</span>
                </li>
              </ul>
            </>
          )}

          {stepName !== "mode" && (
            <div className={styles.nav}>
              {/* Nach dem Schreiben nicht zurueck: der Lauf ist gelaufen. */}
              {stepName === "importDone" ? (
                <span />
              ) : (
                <button
                  type="button"
                  className={styles.back}
                  onClick={() => setStep((s) => Math.max(0, s - 1))}
                  disabled={busy || flow.busy}
                >
                  {t("wizard.back")}
                </button>
              )}
              <button
                className={styles.next}
                type="submit"
                disabled={
                  busy ||
                  flow.busy ||
                  (stepName === "restore" && !backupFile) ||
                  (stepName === "importSource" && !flow.ready)
                }
              >
                {busy || flow.busy
                  ? stepName === "importPreview"
                    ? t("import.applying")
                    : stepName === "importSource"
                      ? t("import.working")
                      : t("wizard.working")
                  : stepName === "importSource"
                    ? t("import.analyzeButton")
                    : stepName === "importPreview"
                      ? t("import.applyButton")
                      : isLast
                        ? stepName === "restore"
                          ? t("wizard.restore.finishButton")
                          : t("wizard.finishButton")
                        : t("wizard.next")}
              </button>
            </div>
          )}
        </form>
    </AuthFrame>
  );
}
