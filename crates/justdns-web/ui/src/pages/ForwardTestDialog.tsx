import { useState, type FormEvent } from "react";

import { Modal } from "../components/Modal";
import {
  ApiError,
  api,
  apiErrorText,
  type ForwardRuleDraft,
  type ForwardTestResult,
  type ForwardTestType,
} from "../lib/api";
import { cleanRule, exampleName, ruleScope } from "../lib/forwarding";
import { useI18n } from "../lib/i18n";
import styles from "./ConditionalForwarding.module.css";

const TYPES: ForwardTestType[] = ["A", "AAAA", "PTR", "SOA", "TXT", "SRV"];

/** Test a rule (saved or unsaved) with a free example name. */
export function ForwardTestDialog({
  rule,
  onClose,
}: {
  rule: ForwardRuleDraft & { id?: string };
  onClose: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(() => exampleName(rule));
  const [type, setType] = useState<ForwardTestType | "">("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<ForwardTestResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function run(event: FormEvent) {
    event.preventDefault();
    const target = name.trim();
    if (!target) return;
    setBusy(true);
    setError(null);
    try {
      setResult(await api.testForwardRule(cleanRule(rule), target, type || undefined));
    } catch (err) {
      setResult(null);
      if (err instanceof ApiError && err.status === 429) setError(t("cf.test.rateLimited"));
      else setError(apiErrorText(err) ?? t("cf.test.failed"));
    } finally {
      setBusy(false);
    }
  }

  const scope = ruleScope(rule) || t("cf.test.unsaved");

  return (
    <Modal open onClose={onClose} title={t("cf.test.title", { zone: scope })} variant="wide">
      <form className={styles.testForm} onSubmit={run}>
        <label className={styles.fieldLabel} htmlFor="cf-test-name">
          {t("cf.test.nameLabel")}
        </label>
        <div className={styles.testRow}>
          <input
            id="cf-test-name"
            className={styles.input}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={rule.kind === "domain" ? "nas.fritz.box" : "192.168.178.20"}
            autoComplete="off"
            spellCheck={false}
          />
          <select
            className={styles.select}
            value={type}
            aria-label={t("cf.test.typeLabel")}
            onChange={(event) => setType(event.target.value as ForwardTestType | "")}
          >
            <option value="">{t("cf.test.typeAuto")}</option>
            {TYPES.map((item) => (
              <option key={item} value={item}>
                {item}
              </option>
            ))}
          </select>
          <button type="submit" className={styles.primaryButton} disabled={busy || !name.trim()}>
            {busy ? t("cf.test.running") : t("cf.test.run")}
          </button>
        </div>
        <p className={styles.fieldHint}>{t("cf.test.nameHint")}</p>
      </form>

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {result ? <TestResult result={result} /> : null}

      <div className={styles.dialogActions}>
        <button type="button" className={styles.ghostButton} onClick={onClose}>
          {t("cf.close")}
        </button>
      </div>
    </Modal>
  );
}

function TestResult({ result }: { result: ForwardTestResult }) {
  const { t } = useI18n();
  const answer = result.answer;
  const reachable = result.targets.some((target) => target.ok);
  const state: "ok" | "warn" | "fail" = !answer
    ? "fail"
    : answer.rcode === "NOERROR"
      ? "ok"
      : reachable
        ? "warn"
        : "fail";
  const via = answer?.via ? result.targets.find((target) => target.target === answer.via) : undefined;

  return (
    <div className={styles.testResult} role="status">
      <div className={styles.verdict} data-state={state}>
        <span className={styles.verdictMark} aria-hidden="true">
          {state === "ok" ? "✓" : state === "warn" ? "!" : "✕"}
        </span>
        <div>
          <p className={styles.verdictText}>
            {state === "ok"
              ? t("cf.test.works")
              : state === "warn"
                ? t("cf.test.answeredRcode", { rcode: answer?.rcode ?? "" })
                : t("cf.test.noAnswer")}
          </p>
          {answer?.via ? (
            <p className={styles.verdictSub}>
              {via?.latencyMs != null
                ? t("cf.test.viaLatency", { target: answer.via, ms: via.latencyMs })
                : t("cf.test.via", { target: answer.via })}
            </p>
          ) : null}
        </div>
      </div>

      {answer ? (
        <div className={styles.tagLine}>
          <span className={styles.tag} data-tone={answer.rcode === "NOERROR" ? "ok" : "warn"}>
            {answer.rcode}
          </span>
          <span className={styles.tag} data-tone={answer.dnssecChecked ? "ok" : undefined}>
            {answer.dnssecChecked ? t("cf.test.dnssecChecked") : t("cf.test.dnssecUnchecked")}
          </span>
          <span className={styles.mono}>{answer.name}</span>
        </div>
      ) : null}

      {answer && answer.records.length > 0 ? (
        <div className={styles.tableWrap}>
          <table className={styles.recordTable}>
            <thead>
              <tr>
                <th>{t("cf.test.colType")}</th>
                <th>{t("cf.test.colData")}</th>
                <th>TTL</th>
              </tr>
            </thead>
            <tbody>
              {answer.records.map((record, i) => (
                <tr key={i}>
                  <td>{record.type}</td>
                  <td className={styles.mono}>{record.data}</td>
                  <td className={styles.mono}>{record.ttl}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : answer ? (
        <p className={styles.muted}>{t("cf.test.noRecords")}</p>
      ) : null}

      {result.reverse ? (
        <p className={styles.reverseLine}>
          <span className={styles.reverseLabel}>{t("cf.test.reverse")}</span>
          <span className={styles.mono}>{result.reverse.ip}</span>
          <span aria-hidden="true">→</span>
          {result.reverse.name ? (
            <span className={styles.mono}>{result.reverse.name}</span>
          ) : (
            <span className={styles.muted}>{t("cf.test.reverseNone")}</span>
          )}
        </p>
      ) : null}

      <div>
        <h3 className={styles.subTitle}>{t("cf.test.targets")}</h3>
        <ul className={styles.targetResults}>
          {result.targets.map((target, i) => (
            <li key={i} className={styles.targetResult}>
              <span className={styles.statusDot} data-on={target.ok} aria-hidden="true" />
              <span className={styles.mono}>{target.target}</span>
              <span className={styles.targetOutcome} data-ok={target.ok}>
                {target.ok
                  ? target.latencyMs != null
                    ? `${target.latencyMs} ms`
                    : t("cf.test.reached")
                  : (target.error ?? t("cf.test.unreachable"))}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
