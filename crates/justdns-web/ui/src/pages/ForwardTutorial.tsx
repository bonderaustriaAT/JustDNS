import { useState } from "react";

import { Modal } from "../components/Modal";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./ConditionalForwarding.module.css";

const STEPS: { title: MessageKey; body: MessageKey; example: MessageKey }[] = [
  { title: "cf.tut.s1.title", body: "cf.tut.s1.body", example: "cf.tut.s1.example" },
  { title: "cf.tut.s2.title", body: "cf.tut.s2.body", example: "cf.tut.s2.example" },
  { title: "cf.tut.s3.title", body: "cf.tut.s3.body", example: "cf.tut.s3.example" },
];

/** Three-step intro. `onClose(finished, dontShow)`: finished = "Los geht's". */
export function ForwardTutorial({
  open,
  onClose,
}: {
  open: boolean;
  onClose: (finished: boolean, dontShow: boolean) => void;
}) {
  const { t } = useI18n();
  const [step, setStep] = useState(0);
  const [dontShow, setDontShow] = useState(false);
  const last = step === STEPS.length - 1;
  const current = STEPS[step];

  return (
    <Modal open={open} onClose={() => onClose(false, dontShow)} title={t("cf.tut.title")}>
      <div className={styles.tutorial}>
        <p className={styles.tutStep}>
          {t("cf.tut.stepOf", { n: step + 1, total: STEPS.length })}
        </p>
        <h3 className={styles.tutTitle}>{t(current.title)}</h3>
        <p className={styles.tutBody}>{t(current.body)}</p>
        <p className={styles.tutExample}>{t(current.example)}</p>
        <div className={styles.tutDots} aria-hidden="true">
          {STEPS.map((_, i) => (
            <span key={i} className={styles.tutDot} data-on={i === step || undefined} />
          ))}
        </div>
        <label className={styles.checkLine}>
          <input
            type="checkbox"
            checked={dontShow}
            onChange={(event) => setDontShow(event.target.checked)}
          />
          {t("cf.tut.dontShow")}
        </label>
        <div className={styles.dialogActions}>
          <button
            type="button"
            className={styles.ghostButton}
            disabled={step === 0}
            onClick={() => setStep((s) => Math.max(0, s - 1))}
          >
            {t("cf.tut.back")}
          </button>
          <button
            type="button"
            className={styles.primaryButton}
            onClick={() => (last ? onClose(true, dontShow) : setStep((s) => s + 1))}
          >
            {last ? t("cf.tut.start") : t("cf.tut.next")}
          </button>
        </div>
      </div>
    </Modal>
  );
}
