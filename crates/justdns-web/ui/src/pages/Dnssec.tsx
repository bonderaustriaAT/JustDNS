import { useEffect, useState, type ReactNode } from "react";

import { api, type DnssecResponse, type DnssecStatus } from "../lib/api";
import { displayName } from "../lib/dns";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Dnssec.module.css";

/** How many validated queries the table shows at once. */
const RECENT_LIMIT = 100;
/** How often to pull fresh verdicts. */
const REFRESH_MS = 2_000;

/** The four verdicts, in the order the verdict rows are laid out. */
const STATES: DnssecStatus[] = ["secure", "insecure", "bogus", "indeterminate"];

/** Fill `{name}` slots of a template with bold values. */
function rich(template: string, vars: Record<string, ReactNode>): ReactNode[] {
  return template
    .split(/\{(\w+)\}/g)
    .map((part, i) => (i % 2 === 1 ? <b key={i}>{vars[part] ?? part}</b> : part));
}

/** Load the DNSSEC verdict counts and the most recent validated queries,
 *  filtered to `filter` when one is set, refreshing every couple of seconds.
 *  Rows already on screen stay put during a refetch so the table never flashes
 *  empty between polls. */
function useDnssec(filter: DnssecStatus | null) {
  const { t } = useI18n();
  const [data, setData] = useState<DnssecResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let active = true;
    const controller = new AbortController();

    async function load() {
      try {
        const next = await api.dnssec(filter ?? undefined, RECENT_LIMIT, controller.signal);
        if (!active) return;
        setData(next);
        setError(null);
        setLoading(false);
      } catch (err) {
        if (!active || controller.signal.aborted) return;
        setError(err instanceof Error ? err.message : t("common.unknownError"));
        setLoading(false);
      }
    }

    load();
    const timer = setInterval(load, REFRESH_MS);
    return () => {
      active = false;
      controller.abort();
      clearInterval(timer);
    };
  }, [filter, t]);

  return { data, error, loading };
}

export function Dnssec() {
  const { t, locale } = useI18n();
  const [filter, setFilter] = useState<DnssecStatus | null>(null);
  const { data, error, loading } = useDnssec(filter);
  const nf = new Intl.NumberFormat(locale);

  const timeFmt = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });

  const counts = data
    ? {
        secure: data.secure,
        insecure: data.insecure,
        bogus: data.bogus,
        indeterminate: data.indeterminate,
      }
    : null;
  const total = counts ? counts.secure + counts.insecure + counts.bogus + counts.indeterminate : 0;
  const rows = data?.recent ?? null;
  const share = (n: number) => (total === 0 ? 0 : (n / total) * 100);
  const securePct = counts ? Math.round(share(counts.secure)) : 0;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <h1 className={styles.title}>{t("dnssec.title")}</h1>
        <p className={styles.say} aria-live="polite">
          {!counts
            ? error
              ? t("dnssec.unreachable", { error })
              : t("dnssec.loading")
            : total === 0
              ? t("dnssec.sayNone")
              : rich(t("dnssec.say"), {
                  total: nf.format(total),
                  pct: `${securePct} %`,
                  bogus: nf.format(counts.bogus),
                })}
        </p>
      </header>

      {counts && counts.bogus > 0 && (
        <div className={styles.alert} role="alert">
          <svg
            className={styles.alertIcon}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M12 3l9 16H3l9-16z" />
            <path d="M12 10v4M12 17.5v.01" />
          </svg>
          <div className={styles.alertText}>
            <strong className={styles.alertTitle}>
              {counts.bogus === 1
                ? t("dnssec.bogusBannerOne")
                : t("dnssec.bogusBanner", { n: counts.bogus })}
            </strong>
            <span className={styles.alertHint}>{t("dnssec.bogusBannerHint")}</span>
          </div>
        </div>
      )}

      <div className={styles.layout}>
        <section className={styles.card} aria-labelledby="dnssec-verdicts">
          <div className={styles.cardHead}>
            <h2 id="dnssec-verdicts" className={styles.cardTitle}>
              {t("dnssec.verdictsTitle")}
            </h2>
            <p className={styles.cardHint}>{t("dnssec.intro")}</p>
          </div>

          {/* Share of each verdict, one quiet stacked bar. */}
          <div className={styles.stack} aria-hidden="true">
            {counts &&
              total > 0 &&
              STATES.map((state) =>
                counts[state] > 0 ? (
                  <span
                    key={state}
                    className={styles.stackPart}
                    data-state={state}
                    style={{ flexGrow: counts[state] }}
                  />
                ) : null,
              )}
          </div>

          <ul className={styles.verdicts} role="group" aria-label={t("dnssec.filterRowHint")}>
            {STATES.map((state) => {
              const active = filter === state;
              const n = counts ? counts[state] : null;
              return (
                <li key={state}>
                  <button
                    type="button"
                    className={styles.verdict}
                    data-state={state}
                    data-active={active || undefined}
                    aria-pressed={active}
                    onClick={() => setFilter(active ? null : state)}
                  >
                    <span className={styles.mark} aria-hidden="true" />
                    <span className={styles.verdictText}>
                      <span className={styles.verdictName}>{t(`dnssec.${state}`)}</span>
                      <span className={styles.verdictDesc}>
                        {t(`dnssec.explain.${state}` as MessageKey)}
                      </span>
                    </span>
                    <span className={styles.verdictNum}>
                      <span className={styles.verdictCount}>{n === null ? "" : nf.format(n)}</span>
                      {n !== null && total > 0 && (
                        <span className={styles.verdictPct}>{Math.round(share(n))} %</span>
                      )}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
          <p className={styles.filterLine}>
            {filter ? (
              <>
                <span className={styles.filtered}>
                  {t("dnssec.filteredTo", { status: t(`dnssec.${filter}`) })}
                </span>
                <button type="button" className={styles.clear} onClick={() => setFilter(null)}>
                  {t("dnssec.clearFilter")}
                </button>
              </>
            ) : (
              t("dnssec.filterRowHint")
            )}
          </p>
        </section>

        <section className={styles.card} aria-labelledby="dnssec-recent">
          <div className={styles.cardHead}>
            <h2 id="dnssec-recent" className={styles.cardTitle}>
              {filter
                ? t("dnssec.recentFilteredTo", {
                    status: t(`dnssec.${filter}`),
                  })
                : t("dnssec.recentTitle")}
            </h2>
          </div>

          {rows === null ? (
            <p className={styles.note}>
              {error
                ? t("dnssec.unreachable", { error })
                : loading
                  ? t("dnssec.loading")
                  : t("common.noData")}
            </p>
          ) : rows.length === 0 ? (
            <div className={styles.empty}>
              <svg
                className={styles.emptyArt}
                viewBox="0 0 64 64"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M32 6l20 8v14c0 13-8.5 23-20 28C20.5 51 12 41 12 28V14z" />
                <path d="M24 32l6 6 11-12" />
              </svg>
              <p className={styles.emptyTitle}>
                {filter ? t("dnssec.noneForState") : t("dnssec.noneRecorded")}
              </p>
              {!filter && total === 0 && (
                <p className={styles.emptyHint}>{t("dnssec.disabledHint")}</p>
              )}
              {filter && (
                <button type="button" className={styles.ghost} onClick={() => setFilter(null)}>
                  {t("dnssec.clearFilter")}
                </button>
              )}
            </div>
          ) : (
            <ol className={styles.list}>
              {rows.map((row, index) => (
                <li
                  key={`${row.at_ms}-${index}`}
                  className={styles.row}
                  data-bogus={row.dnssec === "bogus" || undefined}
                >
                  <span className={styles.domain} title={row.name}>
                    {displayName(row.name)}
                  </span>
                  <span className={styles.meta}>
                    <span className={styles.time}>{timeFmt.format(row.at_ms)}</span>
                    <span
                      className={styles.client}
                      title={row.device_name ? row.client : undefined}
                    >
                      {row.device_name ?? row.client}
                    </span>
                  </span>
                  <span className={styles.statusCell}>
                    {row.dnssec && (
                      <span className={styles.badge} data-state={row.dnssec}>
                        {t(`dnssec.${row.dnssec}`)}
                      </span>
                    )}
                  </span>
                </li>
              ))}
            </ol>
          )}
        </section>
      </div>
    </div>
  );
}
