import { useI18n } from "../lib/i18n";
import type { LogRow } from "../lib/useLogs";
import styles from "./Logs.module.css";

/** The client's name as a green pill after its IP: the device name, else a
 *  PTR name from a forwarding network rule (marked "PTR"). */
export function ClientName({ row }: { row: LogRow }) {
  const { t } = useI18n();
  const name = row.deviceName ?? row.ptrName;
  if (!name) return null;
  const fromPtr = !row.deviceName;
  return (
    <span
      className={styles.namePill}
      title={fromPtr ? t("logs.ptrNameHint", { name }) : name}
    >
      <span className={styles.namePillText}>{name}</span>
      {fromPtr ? <span className={styles.ptrMark}>PTR</span> : null}
    </span>
  );
}
