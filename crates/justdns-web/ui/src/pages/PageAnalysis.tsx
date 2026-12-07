// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";

import { api, type CaptureDomain, type ClientRow, type PageCapture } from "../lib/api";
import { countryName, flagEmoji } from "../lib/geo";
import { useI18n } from "../lib/i18n";
import styles from "./PageAnalysis.module.css";

/** Poll while recording. */
const POLL_MS = 1000;
/** Wave borders. */
const WAVE1_MS = 800;
const WAVE2_MS = 3000;
/** Too few queries: likely browser DoH. */
const DOH_MIN_QUERIES = 3;
const DOH_AFTER_MS = 20_000;
const OTHER = "__other__";

type Allowed = Record<string, "device" | "all">;

function statusColor(row: CaptureDomain): string {
  if (row.status === "blocked") return row.needed ? "var(--warn)" : "var(--s-block)";
  if (row.status === "cache") return "var(--s-cache)";
  if (row.status === "local") return "var(--text-faint)";
  return "var(--s-ok)";
}

function dotKind(row: CaptureDomain): string {
  if (row.status === "blocked") return row.needed ? "need" : "block";
  return row.status;
}

/** Tick step for the time axis. */
function tickStep(totalMs: number): number {
  if (totalMs <= 12_000) return 1000;
  if (totalMs <= 30_000) return 2000;
  if (totalMs <= 60_000) return 5000;
  return 10_000;
}

export function PageAnalysis() {
  const { t, locale } = useI18n();
  const [capture, setCapture] = useState<PageCapture | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [devices, setDevices] = useState<ClientRow[]>([]);
  const [choice, setChoice] = useState("");
  const [other, setOther] = useState("");
  const [busy, setBusy] = useState(false);
  const [showBg, setShowBg] = useState(false);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [allowed, setAllowed] = useState<Allowed>({});
  // Zeile, deren Freigeben-Auswahl offen ist.
  const [choosing, setChoosing] = useState<string | null>(null);
  const [allowError, setAllowError] = useState<string | null>(null);
  const [now, setNow] = useState(Date.now());
  // Server minus browser clock.
  const offset = useRef(0);
  // Drops poll answers older than the last start/stop.
  const epoch = useRef(0);
  const [pending, setPending] = useState<Set<string>>(new Set());

  const load = useCallback(async (signal?: AbortSignal) => {
    const mine = epoch.current;
    try {
      const next = await api.pageCapture(signal);
      if (mine !== epoch.current) return;
      offset.current = next.nowMs - Date.now();
      setCapture(next);
      setError(null);
    } catch (err) {
      if (signal?.aborted) return;
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    api
      .clients(controller.signal)
      .then((view) => {
        const rows = view.clients
          .filter((row) => !row.isRange)
          .sort(
            (a, b) =>
              Number(b.active) - Number(a.active) || (b.lastSeenMs ?? 0) - (a.lastSeenMs ?? 0),
          );
        setDevices(rows);
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [load]);

  // Default device: last capture, else the most recent one.
  useEffect(() => {
    if (choice) return;
    if (capture?.client) setChoice(capture.client);
    else if (devices[0]) setChoice(devices[0].target);
  }, [capture?.client, devices, choice]);

  const running = capture?.state === "running";
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => {
      setNow(Date.now() + offset.current);
      void load();
    }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [running, load]);

  const target = choice === OTHER ? other.trim() : choice;

  async function start() {
    if (!target) return;
    setBusy(true);
    setAllowed({});
    setAllowError(null);
    epoch.current += 1;
    try {
      const next = await api.startPageCapture(target);
      offset.current = next.nowMs - Date.now();
      setCapture(next);
      setError(null);
      setNow(next.nowMs);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  async function stop() {
    setBusy(true);
    epoch.current += 1;
    try {
      setCapture(await api.stopPageCapture());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  async function allow(domain: string, scope: "device" | "all") {
    if (!capture?.client || pending.has(domain)) return;
    setAllowError(null);
    setPending((prev) => new Set(prev).add(domain));
    try {
      if (scope === "device") await api.allowForClient(capture.client, domain);
      else await api.addAllow(domain);
      setAllowed((prev) => ({ ...prev, [domain]: scope }));
    } catch (err) {
      setAllowError(
        t("pa.allowFailed", { error: err instanceof Error ? err.message : String(err) }),
      );
    } finally {
      setPending((prev) => {
        const next = new Set(prev);
        next.delete(domain);
        return next;
      });
    }
  }

  const domains = capture?.domains ?? [];
  const page = domains.filter((row) => !row.background);
  const background = domains.filter((row) => row.background);
  const visible = showBg ? domains : page;

  // Groups by company, the site's own first.
  const groups = useMemo(() => {
    const map = new Map<string, CaptureDomain[]>();
    for (const row of visible) {
      const list = map.get(row.company) ?? [];
      list.push(row);
      map.set(row.company, list);
    }
    const site = capture?.siteCompany;
    return [...map.entries()].sort(
      ([a, ra], [b, rb]) =>
        Number(b === site) - Number(a === site) || ra[0].startMs - rb[0].startMs,
    );
  }, [visible, capture?.siteCompany]);

  const totalMs = useMemo(() => {
    const last = visible.reduce((max, row) => Math.max(max, row.lastMs + row.durationMs), 0);
    return Math.max(WAVE2_MS + 1000, Math.ceil((last + 400) / 1000) * 1000);
  }, [visible]);
  const pct = (ms: number) => `${Math.min(100, (ms / totalMs) * 100)}%`;

  // KPIs.
  const companies = new Set(page.map((row) => row.company));
  const siteCount = page.filter((row) => row.company === capture?.siteCompany).length;
  const countryCount = new Map<string, number>();
  for (const row of page) {
    if (row.country) countryCount.set(row.country, (countryCount.get(row.country) ?? 0) + 1);
  }
  const topCountry = [...countryCount.entries()].sort((a, b) => b[1] - a[1])[0]?.[0];
  const blocked = page.filter((row) => row.status === "blocked");
  const cname = blocked.filter((row) => row.stage === "cname").length;
  const needed = page.filter((row) => row.needed && !allowed[row.name]);
  const hint = needed[0];

  const deviceLabel = capture?.device ?? capture?.client ?? "";
  const elapsed = capture?.startedMs ? (capture.endedMs ?? now) - capture.startedMs : 0;
  const left = capture?.untilMs ? Math.max(0, Math.ceil((capture.untilMs - now) / 1000)) : 0;
  const dohTip =
    capture !== null &&
    capture.state !== "idle" &&
    capture.queries < DOH_MIN_QUERIES &&
    (capture.state === "done" || elapsed > DOH_AFTER_MS);
  const timeFmt = new Intl.DateTimeFormat(locale, { timeStyle: "medium" });

  const toggle = (company: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(company)) next.delete(company);
      else next.add(company);
      return next;
    });

  const step = tickStep(totalMs);
  const ticks: number[] = [];
  for (let ms = 0; ms <= totalMs; ms += step) ticks.push(ms);

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <Link className={styles.back} to="/system">
          {t("pa.back")}
        </Link>
        <h1 className={styles.title}>{t("pa.title")}</h1>
        <p className={styles.intro}>{t("pa.intro")}</p>
      </header>

      {error ? (
        <p className={styles.error} role="alert">
          {t("pa.loadFailed", { error })}
        </p>
      ) : null}

      {/* Recorder */}
      <p className={styles.srOnly} role="status">
        {capture?.state === "running"
          ? t("pa.srRunning")
          : capture?.state === "done"
            ? t("pa.srDone")
            : ""}
      </p>
      <section className={styles.rec}>
        <div className={styles.recL}>
          <span className={styles.recDot} data-state={capture?.state ?? "idle"} aria-hidden="true" />
          <div>
            <p className={styles.recT}>
              {capture?.state === "running"
                ? t("pa.runningTitle", { left: String(left) })
                : capture?.state === "done"
                  ? t("pa.doneTitle", { secs: String(Math.round(elapsed / 1000)) })
                  : t("pa.idleTitle")}
            </p>
            <p className={styles.recS}>
              {capture && capture.state !== "idle" && capture.startedMs ? (
                <>
                  {t("pa.recSub", {
                    device: capture.device ?? "",
                    ip: capture.client ?? "",
                    time: timeFmt.format(new Date(capture.startedMs)),
                  }).trim()}
                  {capture.site ? <>, {t("pa.recSite", { site: capture.site })}</> : null}
                </>
              ) : (
                t("pa.idleSub")
              )}
            </p>
          </div>
        </div>
        <div className={styles.recR}>
          <label className={styles.field}>
            <span className={styles.srOnly}>{t("pa.device")}</span>
            <select
              className={styles.select}
              value={choice}
              disabled={running || busy}
              onChange={(event) => setChoice(event.target.value)}
            >
              {choice === "" ? (
                <option value="" disabled>
                  {t("pa.device")}
                </option>
              ) : null}
              {devices.map((row) => (
                <option key={row.target} value={row.target}>
                  {row.name ? `${row.name} (${row.target})` : row.target}
                </option>
              ))}
              {capture?.client && !devices.some((row) => row.target === capture.client) ? (
                <option value={capture.client}>{capture.device ?? capture.client}</option>
              ) : null}
              <option value={OTHER}>{t("pa.otherIp")}</option>
            </select>
          </label>
          {choice === OTHER ? (
            <label className={styles.field}>
              <span className={styles.srOnly}>{t("pa.otherIp")}</span>
              <input
                className={styles.input}
                value={other}
                disabled={running || busy}
                placeholder={t("pa.ipPlaceholder")}
                onChange={(event) => setOther(event.target.value)}
              />
            </label>
          ) : null}
          {running ? (
            <button className={styles.secondary} type="button" disabled={busy} onClick={() => void stop()}>
              {t("pa.stop")}
            </button>
          ) : (
            <button
              className={styles.primary}
              type="button"
              disabled={busy || !target}
              onClick={() => void start()}
            >
              {capture?.state === "done" ? t("pa.restart") : t("pa.start")}
            </button>
          )}
        </div>
      </section>

      <ul className={styles.tips}>
        <li>{t("pa.tipPrivate")}</li>
        <li>{t("pa.tipNode")}</li>
      </ul>

      {dohTip ? (
        <p className={styles.warnNote} role="status">
          {t("pa.tipDoh")}
        </p>
      ) : null}

      {capture && capture.state !== "idle" ? (
        <>
          {/* KPIs */}
          <div className={styles.kpis}>
            <div className={styles.kpi}>
              <span className={styles.k}>{t("pa.kpiDomains")}</span>
              <b>{page.length}</b>
              <small>{background.length ? t("pa.kpiDomainsSub", { n: String(background.length) }) : " "}</small>
            </div>
            <div className={styles.kpi}>
              <span className={styles.k}>{t("pa.kpiCompanies")}</span>
              <b>{companies.size}</b>
              <small>
                {capture.siteCompany && siteCount
                  ? t("pa.kpiCompaniesSub", { site: capture.siteCompany, n: String(siteCount) })
                  : " "}
              </small>
            </div>
            <div className={styles.kpi}>
              <span className={styles.k}>{t("pa.kpiCountries")}</span>
              <b>{countryCount.size}</b>
              <small>
                {topCountry
                  ? t("pa.kpiCountriesSub", {
                      country: `${flagEmoji(topCountry)} ${countryName(topCountry, locale)}`,
                    })
                  : " "}
              </small>
            </div>
            <div className={styles.kpi}>
              <span className={styles.k}>{t("pa.kpiBlocked")}</span>
              <b data-tone="block">{blocked.length}</b>
              <small>{cname ? t("pa.kpiBlockedSub", { n: String(cname) }) : " "}</small>
            </div>
            <div className={styles.kpi}>
              <span className={styles.k}>{t("pa.kpiNeeded")}</span>
              <b data-tone="need">{needed.length}</b>
              <small>{needed.length ? t("pa.kpiNeededSub") : " "}</small>
            </div>
          </div>

          {/* Probably needed */}
          {hint ? (
            <section className={styles.hint} role="status">
              <span className={styles.hintIc} aria-hidden="true">
                !
              </span>
              <div className={styles.hintBody}>
                <b>{t("pa.hintTitle", { domain: hint.name })}</b>
                <p>{t("pa.hintText")}</p>
              </div>
              <div className={styles.hintActions}>
                <button className={styles.primary} type="button" onClick={() => void allow(hint.name, "device")}>
                  {t("pa.allowDevice", { device: deviceLabel })}
                </button>
                <button className={styles.secondary} type="button" onClick={() => void allow(hint.name, "all")}>
                  {t("pa.allowAll")}
                </button>
              </div>
            </section>
          ) : null}
          {allowError ? (
            <p className={styles.error} role="alert">
              {allowError}
            </p>
          ) : null}

          {/* Waterfall */}
          <section className={styles.wf}>
            <div className={styles.wfHead}>
              <h2 className={styles.k}>{t("pa.wfTitle")}</h2>
              <span className={styles.legend}>
                <span><i className={styles.dot} data-kind="ok" />{t("pa.legendOk")}</span>
                <span><i className={styles.dot} data-kind="cache" />{t("pa.legendCache")}</span>
                <span><i className={styles.dot} data-kind="block" />{t("pa.legendBlocked")}</span>
                <span><i className={styles.dot} data-kind="need" />{t("pa.legendNeeded")}</span>
              </span>
            </div>

            {visible.length === 0 ? (
              <p className={styles.empty}>
                {capture.state === "running" ? t("pa.empty") : t("pa.emptyDone")}
              </p>
            ) : (
              <div className={styles.scroll}>
                <div className={styles.table}>
                  <div className={styles.row} data-kind="head">
                    <div />
                    <div className={styles.waves}>
                      <span style={{ left: 0, width: pct(WAVE1_MS) }}>{t("pa.wave1")}</span>
                      <span style={{ left: pct(WAVE1_MS), width: pct(WAVE2_MS - WAVE1_MS) }}>
                        {t("pa.wave2")}
                      </span>
                      <span style={{ left: pct(WAVE2_MS), width: pct(totalMs - WAVE2_MS) }}>
                        {t("pa.wave3")}
                      </span>
                    </div>
                    <div />
                  </div>

                  {groups.map(([company, rows]) => {
                    const open = !collapsed.has(company);
                    const nb = rows.filter((row) => row.status === "blocked").length;
                    const country = rows.find((row) => row.country)?.country;
                    return (
                      <div key={company} className={styles.group}>
                        <button
                          type="button"
                          className={styles.grp}
                          aria-expanded={open}
                          aria-label={t(open ? "pa.collapse" : "pa.expand", { company })}
                          onClick={() => toggle(company)}
                        >
                          <span className={styles.caret} data-open={open} aria-hidden="true">
                            ▾
                          </span>
                          <b>{company}</b>
                          <span className={styles.faint}>
                            {rows.length === 1 ? t("pa.domain") : t("pa.domains", { n: String(rows.length) })}
                            {country ? ` ${flagEmoji(country)}` : ""}
                          </span>
                          {nb ? <span className={styles.chip}>{t("pa.blockedChip", { n: String(nb) })}</span> : null}
                        </button>
                        {open
                          ? rows.map((row) => {
                              const isBlocked = row.status === "blocked";
                              const reason = isBlocked
                                ? row.stage && row.stage !== "name"
                                  ? t(`pa.stage.${row.stage}` as "pa.stage.cname")
                                  : (row.list ?? "")
                                : "";
                              const label = [
                                row.status === "ok" && row.durationMs ? `${row.durationMs} ms` : "",
                                row.status === "cache" ? t("pa.cache") : "",
                                row.status === "local" ? t("pa.local") : "",
                                row.nxdomain ? t("pa.nxdomain") : "",
                                reason,
                                row.count > 1 ? t("pa.times", { n: String(row.count) }) : "",
                              ]
                                .filter(Boolean)
                                .join(" · ");
                              const width = Math.max(0.6, (row.durationMs / totalMs) * 100);
                              const done = allowed[row.name];
                              return (
                                <div
                                  key={row.name}
                                  className={styles.row}
                                  data-need={row.needed && !done ? "" : undefined}
                                  data-bg={row.background ? "" : undefined}
                                >
                                  <div className={styles.name}>
                                    <span className={styles.dot} data-kind={dotKind(row)} aria-hidden="true" />
                                    <span className={styles.mono} title={row.network ?? undefined}>
                                      {row.name}
                                    </span>
                                  </div>
                                  <div className={styles.lane}>
                                    {isBlocked ? (
                                      <i
                                        className={styles.tick}
                                        style={{ left: pct(row.startMs), background: statusColor(row) }}
                                      />
                                    ) : (
                                      <i
                                        className={styles.bar}
                                        style={{
                                          left: pct(row.startMs),
                                          width: `${Math.min(width, 100 - (row.startMs / totalMs) * 100)}%`,
                                          background: statusColor(row),
                                        }}
                                      />
                                    )}
                                    <span
                                      className={styles.lbl}
                                      style={{ left: `${Math.min((row.startMs / totalMs) * 100 + (isBlocked ? 0.8 : width) + 0.8, 70)}%` }}
                                    >
                                      {label}
                                    </span>
                                  </div>
                                  <div className={styles.act}>
                                    {isBlocked ? (
                                      done ? (
                                        <span
                                          className={styles.allowedTag}
                                          title={
                                            allowed[row.name] === "device"
                                              ? t("pa.allowDevice", { device: deviceLabel })
                                              : t("pa.allowAll")
                                          }
                                        >
                                          {t("pa.allowed")}
                                        </span>
                                      ) : choosing === row.name ? (
                                        <span className={styles.allowChoice} role="group" aria-label={t("pa.allowAsk", { domain: row.name })}>
                                          <button
                                            type="button"
                                            className={styles.smallPrimary}
                                            disabled={pending.has(row.name)}
                                            onClick={() => {
                                              setChoosing(null);
                                              void allow(row.name, "device");
                                            }}
                                          >
                                            {t("pa.allowOnlyDevice", { device: deviceLabel })}
                                          </button>
                                          <button
                                            type="button"
                                            className={styles.small}
                                            disabled={pending.has(row.name)}
                                            onClick={() => {
                                              setChoosing(null);
                                              void allow(row.name, "all");
                                            }}
                                          >
                                            {t("pa.allowEveryone")}
                                          </button>
                                          <button
                                            type="button"
                                            className={styles.small}
                                            aria-label={t("rewrites.cancel")}
                                            onClick={() => setChoosing(null)}
                                          >
                                            ✕
                                          </button>
                                        </span>
                                      ) : (
                                        <button
                                          type="button"
                                          className={row.needed ? styles.smallPrimary : styles.small}
                                          aria-label={t("pa.allowAsk", { domain: row.name })}
                                          aria-expanded={false}
                                          disabled={pending.has(row.name)}
                                          onClick={() => setChoosing(row.name)}
                                        >
                                          {t("pa.allow")}
                                        </button>
                                      )
                                    ) : null}
                                  </div>
                                </div>
                              );
                            })
                          : null}
                      </div>
                    );
                  })}

                  <div className={styles.row} data-kind="axis">
                    <div />
                    <div className={styles.axis}>
                      {ticks.map((ms) => (
                        <span key={ms} style={{ left: pct(ms) }}>
                          {ms / 1000} s
                        </span>
                      ))}
                    </div>
                    <div />
                  </div>
                </div>
              </div>
            )}

            {background.length ? (
              <p className={styles.foot}>
                {showBg
                  ? null
                  : background.length === 1
                    ? t("pa.bgHiddenOne")
                    : t("pa.bgHidden", { n: String(background.length) })}{" "}
                <button type="button" className={styles.link} onClick={() => setShowBg((v) => !v)}>
                  {showBg ? t("pa.bgHide") : t("pa.bgShow")}
                </button>
              </p>
            ) : null}
            {capture.dropped ? (
              <p className={styles.foot}>{t("pa.truncated", { n: String(capture.queries) })}</p>
            ) : null}
          </section>
        </>
      ) : null}
    </div>
  );
}
