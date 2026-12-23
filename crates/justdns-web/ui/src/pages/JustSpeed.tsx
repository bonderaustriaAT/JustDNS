import { useCallback, useEffect, useRef, useState } from "react";
import { NavLink } from "react-router-dom";
import { Toggle } from "../components/Toggle";
import { ICONS } from "../lib/icons";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useSettings } from "../state/settings";
import { api } from "../lib/api";
import type { SpeedConfig, SpeedProgress, SpeedResult, SpeedStats, SpeedSchedule, SpeedPhase } from "../lib/api";
import s from "./JustSpeed.module.css";

// ── Helpers ─────────────────────────────────────────────────────────

const DAY_KEYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;
type DayKey = (typeof DAY_KEYS)[number];

function formatTs(iso: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "medium" }).format(new Date(iso));
}

function colorClass(value: number, expected: number, thresholdPct: number): string {
  if (expected <= 0) return "";
  const pct = (value / expected) * 100;
  if (pct >= 100) return s.good;
  if (pct >= thresholdPct) return s.warn;
  return s.bad;
}

type DayMap = Pick<SpeedSchedule, DayKey>;

function allDaysOn(sched: DayMap): boolean {
  return DAY_KEYS.every((k) => sched[k]);
}

function toggleAllDays(on: boolean): DayMap {
  return { mon: on, tue: on, wed: on, thu: on, fri: on, sat: on, sun: on };
}

const TIME_OPTIONS: string[] = [];
for (let h = 0; h < 24; h++) {
  for (let m = 0; m < 60; m += 30) {
    TIME_OPTIONS.push(`${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`);
  }
}

const DEFAULT_CONFIG: SpeedConfig = {
  serverMode: "auto",
  customServer: null,
  fallbackUrl: "https://speed.hetzner.de/100MB.bin",
  schedule: { mon: true, tue: true, wed: true, thu: true, fri: true, sat: true, sun: true, times: ["06:00"] },
  expected: { downloadMbps: 100, uploadMbps: 40 },
  thresholdPct: 80,
  notify: true,
};

function phaseKey(phase: SpeedPhase): MessageKey {
  switch (phase) {
    case "server":
      return "speed.livePhaseServer";
    case "latency":
      return "speed.livePhaseLatency";
    case "download":
      return "speed.livePhaseDownload";
    case "upload":
      return "speed.livePhaseUpload";
    case "done":
      return "speed.livePhaseDone";
    default:
      return "speed.liveWaiting";
  }
}

/// Gesamtfortschritt aus Phase und Phasenanteil.
const PHASE_WEIGHTS: Record<SpeedPhase, [number, number]> = {
  idle: [0, 0],
  server: [0, 10],
  latency: [10, 15],
  download: [25, 40],
  upload: [65, 35],
  done: [100, 0],
};

function overallPct(p: SpeedProgress): number {
  const [base, span] = PHASE_WEIGHTS[p.phase] ?? [0, 0];
  return Math.min(100, base + (span * Math.min(100, Math.max(0, p.phasePct))) / 100);
}

const PERIODS = ["24h", "7d", "30d", "90d"] as const;
type Period = (typeof PERIODS)[number];

function periodKey(p: Period): MessageKey {
  return `speed.period${p.charAt(0).toUpperCase()}${p.slice(1)}` as MessageKey;
}

// ── Main Component ──────────────────────────────────────────────────

export function JustSpeed() {
  const { t, locale } = useI18n();
  const { settings, update } = useSettings();
  const enabled = settings.modules?.justSpeed?.enabled ?? false;
  const consentGiven = settings.modules?.justSpeed?.consentGiven ?? false;

  const [config, setConfig] = useState<SpeedConfig>(DEFAULT_CONFIG);
  const [results, setResults] = useState<SpeedResult[]>([]);
  const [latest, setLatest] = useState<SpeedResult | null>(null);
  const [stats, setStats] = useState<SpeedStats | null>(null);
  const [period, setPeriod] = useState<Period>("7d");
  const [loading, setLoading] = useState(true);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<SpeedProgress | null>(null);
  const pollRef = useRef<number | null>(null);
  const [error, setError] = useState("");
  const [consenting, setConsenting] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [addingTime, setAddingTime] = useState(false);
  const [newTime, setNewTime] = useState("06:00");

  // ── Load data ─────────────────────────────────────────────────

  const load = useCallback(async () => {
    try {
      const [cfg, lat, res, st] = await Promise.all([
        api.speedConfig(),
        api.speedLatest(),
        api.speedResults(20),
        api.speedStats(period),
      ]);
      setConfig(cfg);
      setLatest(lat);
      setResults(res);
      setStats(st);
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    } finally {
      setLoading(false);
    }
  }, [period]);

  useEffect(() => {
    if (enabled && consentGiven) load();
  }, [enabled, consentGiven, load]);

  // ── Config save ───────────────────────────────────────────────

  const saveConfig = async (patch: Partial<SpeedConfig>) => {
    const next = { ...config, ...patch };
    setConfig(next);
    setError("");
    try {
      await api.saveSpeedConfig(next);
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  // ── Consent ───────────────────────────────────────────────────

  const handleConsent = async () => {
    setConsenting(true);
    setError("");
    try {
      await api.giveSpeedConsent();
      const mods = settings.modules ?? {} as any;
      update("modules", { ...mods, justSpeed: { ...mods.justSpeed, consentGiven: true, consentTs: new Date().toISOString() } });
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    } finally {
      setConsenting(false);
    }
  };

  // ── Live-Werte waehrend des Tests ─────────────────────────────

  useEffect(() => {
    if (!running) {
      if (pollRef.current !== null) {
        window.clearInterval(pollRef.current);
        pollRef.current = null;
      }
      return;
    }
    let cancelled = false;
    const tick = async () => {
      try {
        const p = await api.speedProgress();
        if (!cancelled) setProgress(p);
      } catch {}
    };
    tick();
    pollRef.current = window.setInterval(tick, 500);
    return () => {
      cancelled = true;
      if (pollRef.current !== null) {
        window.clearInterval(pollRef.current);
        pollRef.current = null;
      }
    };
  }, [running]);

  // ── Run test ──────────────────────────────────────────────────

  const runTest = async () => {
    setRunning(true);
    setProgress(null);
    setError("");
    try {
      const result = await api.runSpeedTest();
      setLatest(result);
      setResults((prev) => [result, ...prev].slice(0, 20));
      const st = await api.speedStats(period);
      setStats(st);
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    } finally {
      setRunning(false);
      setProgress(null);
    }
  };

  // ── Period change ─────────────────────────────────────────────

  const handlePeriod = async (p: Period) => {
    setPeriod(p);
    try {
      const [res, st] = await Promise.all([api.speedResults(20), api.speedStats(p)]);
      setResults(res);
      setStats(st);
    } catch {}
  };

  // ── Schedule helpers ──────────────────────────────────────────

  const toggleDay = (day: DayKey) => {
    saveConfig({ schedule: { ...config.schedule, [day]: !config.schedule[day] } });
  };

  const toggleDaily = () => {
    const all = allDaysOn(config.schedule);
    saveConfig({ schedule: { ...config.schedule, ...toggleAllDays(!all) } });
  };

  const addTime = () => {
    if (config.schedule.times.includes(newTime)) return;
    const times = [...config.schedule.times, newTime].sort();
    saveConfig({ schedule: { ...config.schedule, times } });
    setAddingTime(false);
  };

  const removeTime = (time: string) => {
    const times = config.schedule.times.filter((t) => t !== time);
    saveConfig({ schedule: { ...config.schedule, times } });
  };

  // ── Off state ─────────────────────────────────────────────────

  if (!enabled) {
    return (
      <div className={s.page}>
        <div className={s.off}>
          <div className={s.offIcon}>{ICONS.justspeed}</div>
          <span>{t("speed.off")}</span>
          <NavLink to="/module" style={{ color: "var(--signal)", fontWeight: 600 }}>
            Module
          </NavLink>
        </div>
      </div>
    );
  }

  // ── Consent required ──────────────────────────────────────────

  if (!consentGiven) {
    return (
      <div className={s.page}>
        <header className={s.header}>
          <div className={s.headerLeft}>
            <div className={s.headerIcon}>{ICONS.justspeed}</div>
            <h1 className={s.title}>{t("speed.title")}</h1>
          </div>
        </header>
        <p className={s.lead}>{t("speed.lead")}</p>

        <div className={s.card} style={{ marginTop: 32 }}>
          <h2 className={s.cardTitle}>{t("speed.consentTitle")}</h2>
          <div className={s.cardBody}>
            <p className={s.consentBody}>{t("speed.consentBody")}</p>
            <div className={s.consentActions}>
              <NavLink to="/module" className={s.btnSecondary}>{t("speed.consentCancel")}</NavLink>
              <button className={s.btnPrimary} onClick={handleConsent} disabled={consenting}>{consenting ? "…" : t("speed.consentAccept")}</button>
            </div>
          </div>
        </div>
      </div>
    );
  }

  // ── Loading ───────────────────────────────────────────────────

  if (loading) {
    return (
      <div className={s.page}>
        <header className={s.header}>
          <div className={s.headerLeft}>
            <div className={s.headerIcon}>{ICONS.justspeed}</div>
            <h1 className={s.title}>{t("speed.title")}</h1>
          </div>
        </header>
      </div>
    );
  }

  // ── Main render ───────────────────────────────────────────────

  const dl = config.expected.downloadMbps;
  const ul = config.expected.uploadMbps;
  const th = config.thresholdPct;
  const daily = allDaysOn(config.schedule);

  return (
    <div className={s.page}>
      {/* Header */}
      <header className={s.header}>
        <div className={s.headerLeft}>
          <div className={s.headerIcon}>{ICONS.justspeed}</div>
          <h1 className={s.title}>{t("speed.title")}</h1>
        </div>
      </header>
      <p className={s.lead}>{t("speed.lead")}</p>

      {error && <p style={{ color: "var(--danger)", marginTop: 8 }}>{error}</p>}

      {/* Hero: last result + test button */}
      <section className={s.hero}>
        {latest ? (
          <>
            <div className={s.heroMain}>
              <div className={s.heroBig}>
                <span className={s.heroBigLabel}>{t("speed.download")}</span>
                <span className={`${s.heroBigValue} ${colorClass(latest.downloadMbps, dl, th)}`}>
                  {latest.downloadMbps.toFixed(1)}
                </span>
                <span className={s.heroBigUnit}>{t("speed.mbps")}</span>
              </div>
              <div className={s.heroBig}>
                <span className={s.heroBigLabel}>{t("speed.upload")}</span>
                <span className={`${s.heroBigValue} ${colorClass(latest.uploadMbps, ul, th)}`}>
                  {latest.uploadMbps.toFixed(1)}
                </span>
                <span className={s.heroBigUnit}>{t("speed.mbps")}</span>
              </div>
            </div>
            <div className={s.heroSecondary}>
              <div className={s.heroStat}>
                <span className={s.heroStatLabel}>{t("speed.latency")}</span>
                <span className={s.heroStatValue}>{latest.latencyMs.toFixed(1)} {t("speed.ms")}</span>
              </div>
              <div className={s.heroStat}>
                <span className={s.heroStatLabel}>{t("speed.jitter")}</span>
                <span className={s.heroStatValue}>{latest.jitterMs.toFixed(1)} {t("speed.ms")}</span>
              </div>
              <div className={s.heroStat}>
                <span className={s.heroStatLabel}>{t("speed.packetLoss")}</span>
                <span className={s.heroStatValue}>{latest.packetLossPct.toFixed(1)} {t("speed.pct")}</span>
              </div>
            </div>
            <div className={s.heroServer}>
              {t("speed.server")}: {latest.serverName} &middot; {t("speed.lastTest")}: {formatTs(latest.timestamp, locale)}
            </div>
          </>
        ) : (
          <div className={s.empty}>
            <span className={s.emptyTitle}>{t("speed.noResults")}</span>
            <span className={s.emptySub}>{t("speed.noResultsSub")}</span>
          </div>
        )}
        {running && (
          <div className={s.live}>
            <div className={s.liveHead}>
              <span className={s.livePhase}>{t(phaseKey(progress?.phase ?? "idle"))}</span>
              {progress?.serverName && <span className={s.liveServer}>{progress.serverName}</span>}
            </div>
            <div className={s.liveBar}>
              <div className={s.liveBarFill} style={{ width: `${overallPct(progress ?? { phase: "idle", phasePct: 0 } as SpeedProgress)}%` }} />
            </div>
            <div className={s.liveValues}>
              <div className={s.liveValue}>
                <span className={s.liveValueLabel}>{t("speed.download")}</span>
                <span className={`${s.liveValueNum} ${progress?.phase === "download" ? s.liveActive : ""}`}>
                  {(progress?.downloadMbps ?? 0).toFixed(1)}
                </span>
                <span className={s.liveValueUnit}>{t("speed.mbps")}</span>
              </div>
              <div className={s.liveValue}>
                <span className={s.liveValueLabel}>{t("speed.upload")}</span>
                <span className={`${s.liveValueNum} ${progress?.phase === "upload" ? s.liveActive : ""}`}>
                  {(progress?.uploadMbps ?? 0).toFixed(1)}
                </span>
                <span className={s.liveValueUnit}>{t("speed.mbps")}</span>
              </div>
              <div className={s.liveValue}>
                <span className={s.liveValueLabel}>{t("speed.latency")}</span>
                <span className={`${s.liveValueNum} ${progress?.phase === "latency" ? s.liveActive : ""}`}>
                  {(progress?.latencyMs ?? 0).toFixed(1)}
                </span>
                <span className={s.liveValueUnit}>{t("speed.ms")}</span>
              </div>
            </div>
          </div>
        )}
        <div className={s.heroActions}>
          <button className={`${s.testBtn} ${running ? s.pulsing : ""}`} disabled={running} onClick={runTest}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <polygon points="5 3 19 12 5 21 5 3" />
            </svg>
            {running ? t("speed.running") : t("speed.runNow")}
          </button>
        </div>
      </section>

      {/* Stats grid */}
      {stats && stats.count > 0 && (
        <div className={s.statsGrid}>
          <div className={s.statCard}>
            <span className={s.statLabel}>{t("speed.avg")} {t("speed.download")}</span>
            <span className={`${s.statValue} ${colorClass(stats.avgDownload, dl, th)}`}>
              {stats.avgDownload.toFixed(1)} <span className={s.statUnit}>{t("speed.mbps")}</span>
            </span>
          </div>
          <div className={s.statCard}>
            <span className={s.statLabel}>{t("speed.avg")} {t("speed.upload")}</span>
            <span className={`${s.statValue} ${colorClass(stats.avgUpload, ul, th)}`}>
              {stats.avgUpload.toFixed(1)} <span className={s.statUnit}>{t("speed.mbps")}</span>
            </span>
          </div>
          <div className={s.statCard}>
            <span className={s.statLabel}>{t("speed.avg")} {t("speed.latency")}</span>
            <span className={s.statValue}>
              {stats.avgLatency.toFixed(1)} <span className={s.statUnit}>{t("speed.ms")}</span>
            </span>
          </div>
          <div className={s.statCard}>
            <span className={s.statLabel}>{t("speed.max")} {t("speed.latency")}</span>
            <span className={s.statValue}>
              {stats.maxLatency.toFixed(1)} <span className={s.statUnit}>{t("speed.ms")}</span>
            </span>
          </div>
        </div>
      )}

      {/* History */}
      <section className={s.historySection}>
        <h2 className={s.sectionTitle}>{t("speed.history")}</h2>
        <div className={s.periodPills}>
          {PERIODS.map((p) => (
            <button
              key={p}
              className={p === period ? s.periodPillActive : s.periodPill}
              onClick={() => handlePeriod(p)}
            >
              {t(periodKey(p))}
            </button>
          ))}
        </div>

        {results.length > 0 ? (
          <div className={s.tableWrap}>
            <table className={s.table}>
              <thead>
                <tr>
                  <th>{t("speed.lastTest")}</th>
                  <th>{t("speed.download")}</th>
                  <th>{t("speed.upload")}</th>
                  <th>{t("speed.latency")}</th>
                  <th>{t("speed.jitter")}</th>
                  <th>{t("speed.packetLoss")}</th>
                  <th>{t("speed.server")}</th>
                </tr>
              </thead>
              <tbody>
                {results.map((r) => (
                  <tr key={r.id}>
                    <td className={s.mono}>{formatTs(r.timestamp, locale)}</td>
                    <td className={colorClass(r.downloadMbps, dl, th)}>{r.downloadMbps.toFixed(1)}</td>
                    <td className={colorClass(r.uploadMbps, ul, th)}>{r.uploadMbps.toFixed(1)}</td>
                    <td>{r.latencyMs.toFixed(1)}</td>
                    <td>{r.jitterMs.toFixed(1)}</td>
                    <td>{r.packetLossPct.toFixed(1)}</td>
                    <td>{r.serverName}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <div className={s.empty} style={{ marginTop: 16 }}>
            <span className={s.emptySub}>{t("speed.noResults")}</span>
          </div>
        )}
      </section>

      {/* Scheduler */}
      <section className={s.card}>
        <div className={s.cardHeader}>
          <h2 className={s.cardTitle}>{t("speed.schedule")}</h2>
        </div>
        <div className={s.cardBody}>
          <div className={s.dayChips}>
            <button className={daily ? s.dayChipDailyActive : s.dayChipDaily} onClick={toggleDaily}>
              {t("speed.scheduleDaily")}
            </button>
            {DAY_KEYS.map((day) => (
              <button
                key={day}
                className={config.schedule[day] ? s.dayChipActive : s.dayChip}
                onClick={() => toggleDay(day)}
              >
                {t(`speed.${day}` as MessageKey)}
              </button>
            ))}
          </div>

          <div className={s.timeTags}>
            {config.schedule.times.map((time) => (
              <span key={time} className={s.timeTag}>
                {time}
                <button className={s.timeTagRemove} onClick={() => removeTime(time)} aria-label="Remove">
                  <svg viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="2">
                    <line x1="3" y1="3" x2="11" y2="11" />
                    <line x1="11" y1="3" x2="3" y2="11" />
                  </svg>
                </button>
              </span>
            ))}
            {addingTime ? (
              <>
                <select className={s.timeSelect} value={newTime} onChange={(e) => setNewTime(e.target.value)}>
                  {TIME_OPTIONS.filter((t) => !config.schedule.times.includes(t)).map((t) => (
                    <option key={t} value={t}>{t}</option>
                  ))}
                </select>
                <button className={s.btnPrimary} style={{ padding: "6px 14px", fontSize: "0.85rem" }} onClick={addTime}>+</button>
                <button className={s.btnSecondary} style={{ padding: "6px 14px", fontSize: "0.85rem" }} onClick={() => setAddingTime(false)}>&times;</button>
              </>
            ) : (
              <button className={s.addTimeBtn} onClick={() => setAddingTime(true)}>
                + {t("speed.addTime")}
              </button>
            )}
          </div>

          {/* Mini week preview */}
          <div className={s.miniPreview}>
            {DAY_KEYS.map((day) => (
              <div key={day} className={s.miniCol}>
                {config.schedule.times.map((time) => (
                  <span key={time} className={config.schedule[day] ? s.miniDot : s.miniDotOff} title={time} />
                ))}
                <span className={s.miniLabel}>{t(`speed.${day}` as MessageKey)}</span>
              </div>
            ))}
          </div>
        </div>
      </section>

      {/* Settings (collapsible) */}
      <section className={s.card}>
        <button
          className={s.settingsToggle}
          aria-expanded={settingsOpen}
          onClick={() => setSettingsOpen(!settingsOpen)}
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <polyline points="6 9 12 15 18 9" />
          </svg>
          {t("speed.settings")}
        </button>

        {settingsOpen && (
          <div className={s.settingsBody}>
            {/* Expected download */}
            <div className={s.field}>
              <label className={s.fieldLabel}>{t("speed.expectedDown")}</label>
              <div className={s.fieldInputWithUnit}>
                <input
                  type="number"
                  min={1}
                  value={config.expected.downloadMbps}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (v > 0) saveConfig({ expected: { ...config.expected, downloadMbps: v } });
                  }}
                />
                <span className={s.fieldUnit}>{t("speed.mbps")}</span>
              </div>
            </div>

            {/* Expected upload */}
            <div className={s.field}>
              <label className={s.fieldLabel}>{t("speed.expectedUp")}</label>
              <div className={s.fieldInputWithUnit}>
                <input
                  type="number"
                  min={1}
                  value={config.expected.uploadMbps}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (v > 0) saveConfig({ expected: { ...config.expected, uploadMbps: v } });
                  }}
                />
                <span className={s.fieldUnit}>{t("speed.mbps")}</span>
              </div>
            </div>

            {/* Threshold slider */}
            <div className={s.field}>
              <label className={s.fieldLabel}>{t("speed.threshold")}</label>
              <div className={s.rangeRow}>
                <input
                  type="range"
                  min={10}
                  max={100}
                  value={config.thresholdPct}
                  onChange={(e) => saveConfig({ thresholdPct: Number(e.target.value) })}
                />
                <span className={s.rangeVal}>{config.thresholdPct} %</span>
              </div>
              <span className={s.fieldHint}>{t("speed.thresholdHint")}</span>
            </div>

            {/* Notifications toggle */}
            <div className={s.field}>
              <label className={s.fieldLabel}>{t("speed.notify")}</label>
              <div className={s.toggleRow}>
                <Toggle label="" checked={config.notify} onChange={(v) => saveConfig({ notify: v })} />
              </div>
            </div>

            {/* Server mode */}
            <div className={s.field}>
              <label className={s.fieldLabel}>{t("speed.serverMode")}</label>
              <div className={s.radioGroup}>
                <label className={s.radioLabel}>
                  <input
                    type="radio"
                    name="serverMode"
                    checked={config.serverMode === "auto"}
                    onChange={() => saveConfig({ serverMode: "auto" })}
                  />
                  {t("speed.serverAuto")}
                </label>
                <label className={s.radioLabel}>
                  <input
                    type="radio"
                    name="serverMode"
                    checked={config.serverMode === "custom"}
                    onChange={() => saveConfig({ serverMode: "custom" })}
                  />
                  {t("speed.serverCustom")}
                </label>
              </div>
            </div>

            {/* Custom server URL */}
            {config.serverMode === "custom" && (
              <div className={s.field}>
                <label className={s.fieldLabel}>{t("speed.customUrl")}</label>
                <input
                  className={s.fieldInput}
                  type="url"
                  placeholder="https://your-librespeed-server.example.com"
                  value={config.customServer ?? ""}
                  onChange={(e) => saveConfig({ customServer: e.target.value || null })}
                />
              </div>
            )}
          </div>
        )}
      </section>
    </div>
  );
}
