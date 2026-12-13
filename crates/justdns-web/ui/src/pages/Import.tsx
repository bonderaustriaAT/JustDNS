// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

// Dauerhafte Seite der Uebernahme aus Pi-hole und AdGuard Home. Dieselben drei
// Schritte wie im Setup-Assistenten, nur jederzeit erreichbar.

import {
  ImportDoneStep,
  ImportPreviewStep,
  ImportSourceStep,
  useImportFlow,
  type ImportStage,
} from "../components/ImportFlow";
import { InfoHint } from "../components/InfoHint";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import rw from "./Rewrites.module.css";
import styles from "./Import.module.css";

const STAGES: ImportStage[] = ["source", "preview", "done"];

export function Import() {
  const { t } = useI18n();
  const { isAdmin, isPrimary } = useAuth();
  const flow = useImportFlow();
  const canWrite = isAdmin && isPrimary;
  const index = STAGES.indexOf(flow.stage);

  return (
    <div className={rw.page}>
      <header className={rw.head}>
        <div className={rw.headText}>
          <h1 className={rw.title}>
            {t("import.title")}
            <InfoHint label={t("import.title")} text={t("import.hint")} />
          </h1>
          <p className={rw.say}>{t("import.lead")}</p>
        </div>
      </header>

      {!canWrite ? (
        <p className={rw.banner} role="status">
          {t("import.readOnly")}
        </p>
      ) : null}

      {flow.error ? (
        <p className={rw.banner} role="alert">
          {flow.error}
        </p>
      ) : null}

      <section className={rw.card}>
        <div className={styles.body}>
          <ol className={styles.stages} aria-label={t("import.stepsLabel")}>
            {STAGES.map((stage, position) => (
              <li
                key={stage}
                className={styles.stage}
                data-state={position === index ? "current" : position < index ? "done" : "todo"}
                aria-current={position === index ? "step" : undefined}
              >
                <span className={styles.stageNumber}>{position + 1}</span>
                <span className={styles.stageName}>{t(`import.stage.${stage}` as MessageKey)}</span>
              </li>
            ))}
          </ol>

          {flow.stage === "source" ? <ImportSourceStep flow={flow} /> : null}
          {flow.stage === "preview" ? <ImportPreviewStep flow={flow} /> : null}
          {flow.stage === "done" ? <ImportDoneStep flow={flow} /> : null}

          <div className={styles.nav}>
            {flow.stage === "source" ? (
              <button
                type="button"
                className={rw.btn}
                disabled={flow.busy || !flow.ready || !canWrite}
                onClick={() => void flow.analyze()}
              >
                {flow.busy ? t("import.working") : t("import.analyzeButton")}
              </button>
            ) : null}
            {flow.stage === "preview" ? (
              <>
                <button type="button" className={rw.btnGhost} disabled={flow.busy} onClick={flow.back}>
                  {t("import.backButton")}
                </button>
                <button
                  type="button"
                  className={rw.btn}
                  disabled={flow.busy || !canWrite}
                  onClick={() => void flow.apply()}
                >
                  {flow.busy ? t("import.applying") : t("import.applyButton")}
                </button>
              </>
            ) : null}
            {flow.stage === "done" ? (
              <button type="button" className={rw.btnGhost} onClick={flow.reset}>
                {t("import.againButton")}
              </button>
            ) : null}
          </div>
        </div>
      </section>
    </div>
  );
}
