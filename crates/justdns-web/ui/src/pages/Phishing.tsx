import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import {
  DEFAULT_NOTIFICATIONS,
  DEFAULT_PHISHING,
  api,
  type Phishing as PhishingSettings,
  type PhishingBrand,
  type PhishingMode,
  type Preset,
  type QueryRow,
  type ServerSettings,
  type Subscription,
} from "../lib/api";
import { displayName } from "../lib/dns";
import { useI18n } from "../lib/i18n";
import { usePendingFeedPoll } from "../lib/usePendingFeedPoll";
import type { MessageKey } from "../lib/messages";
import styles from "./Phishing.module.css";

/** Debounce before persisting a settings edit, so dragging a toggle or typing a
 *  brand does not post on every keystroke. */
const SAVE_DEBOUNCE_MS = 400;
/** How many recent queries to scan for phishing hits, and how often. */
const HITS_SCAN = 500;
const HITS_SHOWN = 20;
const HITS_REFRESH_MS = 5_000;

/** The shipped brand groups, in display order, with their heading message key. */
const GROUPS: {
  id: string;
  labelKey: "phishing.groupTechMail" | "phishing.groupBanksAt" | "phishing.groupBanksDe";
}[] = [
  { id: "tech-mail", labelKey: "phishing.groupTechMail" },
  { id: "banks-at", labelKey: "phishing.groupBanksAt" },
  { id: "banks-de", labelKey: "phishing.groupBanksDe" },
];

/** The status of one preset's background feed: which of the three status keys
 *  the row shows. `off` is for a row whose feed is not on. */
function feedState(subs: Subscription[], key: string): "off" | "loading" | "ok" | "error" {
  const sub = subs.find((s) => s.preset === key);
  if (!sub || !sub.enabled) return "off";
  if (sub.lastError) return "error";
  if (sub.lastFetchedMs !== undefined && sub.lastCount !== undefined) return "ok";
  return "loading";
}

/** The status text for one preset's background feed, matching the state above. */
function feedStatusText(
  subs: Subscription[],
  key: string,
  t: ReturnType<typeof useI18n>["t"],
  locale: string,
): string {
  const sub = subs.find((s) => s.preset === key);
  if (sub?.lastError) return t("phishing.feedError");
  if (sub?.lastFetchedMs !== undefined && sub?.lastCount !== undefined) {
    return t("phishing.feedCount", {
      n: sub.lastCount.toLocaleString(locale),
    });
  }
  return t("phishing.feedFetching");
}

/** Fill `{name}` slots of a template with bold values. */
function rich(template: string, vars: Record<string, ReactNode>): ReactNode[] {
  return template
    .split(/\{(\w+)\}/g)
    .map((part, i) => (i % 2 === 1 ? <b key={i}>{vars[part] ?? part}</b> : part));
}

/** Small line icons, drawn in the current text colour. */
const PLUS = (
  <svg
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="2"
    strokeLinecap="round"
    aria-hidden="true"
  >
    <path d="M12 5v14M5 12h14" />
  </svg>
);
const CROSS = (
  <svg
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="2"
    strokeLinecap="round"
    aria-hidden="true"
  >
    <path d="M6 6l12 12M18 6L6 18" />
  </svg>
);
const CHECK = (
  <svg
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="2.4"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M5 12.5l4.5 4.5L19 7.5" />
  </svg>
);

/** A two-way warn/block segmented control. */
function ModeSegment({
  value,
  onChange,
  labelId,
}: {
  value: PhishingMode;
  onChange: (next: PhishingMode) => void;
  labelId: string;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.segment} role="group" aria-labelledby={labelId}>
      {(["warn", "block"] as PhishingMode[]).map((mode) => (
        <button
          key={mode}
          type="button"
          className={styles.segmentButton}
          data-active={value === mode || undefined}
          data-mode={mode}
          aria-pressed={value === mode}
          onClick={() => onChange(mode)}
        >
          {t(mode === "warn" ? "phishing.modeWarn" : "phishing.modeBlock")}
        </button>
      ))}
    </div>
  );
}

export function Phishing() {
  const { t, locale } = useI18n();
  const [settings, setSettings] = useState<ServerSettings | null>(null);
  const [brands, setBrands] = useState<PhishingBrand[]>([]);
  const [presets, setPresets] = useState<Preset[]>([]);
  // The feed rows behind the NRD presets, for the per-feed status line: what a
  // just-activated feed is doing (loading, its domain count, or its failure).
  const [subs, setSubs] = useState<Subscription[]>([]);
  const [hits, setHits] = useState<QueryRow[]>([]);
  // All flagged rows in the scanned window, for the head sentence.
  const [hitStats, setHitStats] = useState<{
    total: number;
    blocked: number;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const saveTimer = useRef<number | undefined>(undefined);

  // Initial load: settings, the shipped brand catalogue and the lists view (for
  // the NRD feed presets). A failure leaves the page in its error state.
  useEffect(() => {
    const controller = new AbortController();
    Promise.all([
      api.settings(controller.signal),
      api.phishingBrands(controller.signal),
      api.lists(controller.signal),
    ])
      .then(([server, brandList, lists]) => {
        setSettings(server);
        setBrands(brandList);
        setPresets(lists.presets);
        setSubs(lists.subscriptions);
        setError(null);
      })
      .catch((err) => {
        if (controller.signal.aborted) return;
        setError(err instanceof Error ? err.message : t("common.unknownError"));
      });
    return () => controller.abort();
  }, [t]);

  // A freshly switched-on NRD feed downloads in the background; while that is
  // going on, re-pull the lists view so the status line under the toggle
  // resolves to a count or an error on its own.
  usePendingFeedPoll(subs, (lists) => {
    setPresets(lists.presets);
    setSubs(lists.subscriptions);
  });

  // Poll the recent query ring for rows the detector flagged, for the preview.
  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    async function load() {
      try {
        const rows = await api.queries(HITS_SCAN, "", controller.signal);
        if (!active) return;
        const flagged = rows.filter((row) => row.phishing);
        setHits(flagged.slice(0, HITS_SHOWN));
        setHitStats({
          total: flagged.length,
          blocked: flagged.filter((row) => row.phishing?.blocked).length,
        });
      } catch {
        // A failed poll keeps the last preview; the next tick retries.
      }
    }
    load();
    const timer = window.setInterval(load, HITS_REFRESH_MS);
    return () => {
      active = false;
      controller.abort();
      window.clearInterval(timer);
    };
  }, []);

  // Debounced read-modify-write: only the keys this page owns (phishing,
  // notifications.onPhishing) go onto the fresh full server object.
  const scheduleSave = useCallback((next: ServerSettings) => {
    if (saveTimer.current !== undefined) window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      api
        .patchSettings((current) => ({
          ...current,
          phishing: next.phishing,
          notifications: {
            ...DEFAULT_NOTIFICATIONS,
            ...current.notifications,
            onPhishing: next.notifications?.onPhishing ?? false,
          },
        }))
        .catch(() => {
          // A failed save leaves the optimistic UI in place; the next edit retries.
        });
    }, SAVE_DEBOUNCE_MS);
  }, []);

  const phishing: PhishingSettings = settings?.phishing ?? DEFAULT_PHISHING;
  const onPhishing = settings?.notifications?.onPhishing ?? false;
  const hasWebhook = Boolean(settings?.notifications?.webhookUrl?.trim());

  const patch = useCallback(
    (partial: Partial<PhishingSettings>) => {
      setSettings((prev) => {
        if (!prev) return prev;
        const base = prev.phishing ?? DEFAULT_PHISHING;
        const next: ServerSettings = {
          ...prev,
          phishing: { ...base, ...partial },
        };
        scheduleSave(next);
        return next;
      });
    },
    [scheduleSave],
  );

  const setAlert = useCallback(
    (on: boolean) => {
      setSettings((prev) => {
        if (!prev) return prev;
        const notifications = {
          ...DEFAULT_NOTIFICATIONS,
          ...prev.notifications,
          onPhishing: on,
        };
        const next: ServerSettings = { ...prev, notifications };
        scheduleSave(next);
        return next;
      });
    },
    [scheduleSave],
  );

  const toggleBuiltin = useCallback(
    (id: string, on: boolean) => {
      const off = new Set(phishing.disabledBuiltinBrands);
      if (on) off.delete(id);
      else off.add(id);
      patch({ disabledBuiltinBrands: [...off] });
    },
    [patch, phishing.disabledBuiltinBrands],
  );

  const addBrand = useCallback(() => {
    const value = draft.trim().toLowerCase();
    if (!value || phishing.brands.includes(value)) {
      setDraft("");
      return;
    }
    patch({ brands: [...phishing.brands, value] });
    setDraft("");
  }, [draft, patch, phishing.brands]);

  const removeBrand = useCallback(
    (value: string) => patch({ brands: phishing.brands.filter((b) => b !== value) }),
    [patch, phishing.brands],
  );

  const setRow = (key: string, on: boolean) =>
    setPresets((rows) =>
      rows.map((row) => (row.key === key ? { ...row, active: on, enabled: on } : row)),
    );

  const togglePreset = useCallback((key: string, on: boolean) => {
    // Flip the row at once so the switch feels instant. The server only sets the
    // flag and pulls the (large, ~40 MB) feed in the background, so waiting for
    // the round-trip would freeze the toggle for no reason. On failure we revert
    // just this row, leaving any other row the user touched meanwhile untouched.
    setRow(key, on);
    api
      .setPreset(key, on)
      .then((lists) => {
        setPresets(lists.presets);
        setSubs(lists.subscriptions);
      })
      .catch(() => setRow(key, !on));
  }, []);

  const nrdPresets = useMemo(() => presets.filter((p) => p.category === "nrd"), [presets]);
  const disabled = new Set(phishing.disabledBuiltinBrands);
  const timeFmt = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
  const nf = new Intl.NumberFormat(locale);

  if (!settings) {
    return (
      <div className={styles.page}>
        <header className={styles.head}>
          <div className={styles.headText}>
            <h1 className={styles.title}>{t("phishing.title")}</h1>
            <p className={styles.say}>
              {error ? t("phishing.unreachable", { error }) : t("phishing.loading")}
            </p>
          </div>
        </header>
      </div>
    );
  }

  const say = !phishing.enabled
    ? t("phishing.sayOff")
    : hitStats === null
      ? t("phishing.sayOn")
      : hitStats.total === 0
        ? t("phishing.sayOnNone", { n: nf.format(HITS_SCAN) })
        : rich(t(hitStats.total === 1 ? "phishing.sayOnHitsOne" : "phishing.sayOnHits"), {
            n: nf.format(hitStats.total),
            scan: nf.format(HITS_SCAN),
            blocked: nf.format(hitStats.blocked),
          });

  return (
    <WriteGuard>
      <div className={styles.page}>
        <header className={styles.head}>
          <div className={styles.headText}>
            <h1 className={styles.title}>{t("phishing.title")}</h1>
            <p className={styles.say} aria-live="polite">
              {say}
            </p>
          </div>
          <div className={styles.master} data-on={phishing.enabled || undefined}>
            <span className={styles.masterText}>
              <span className={styles.masterLabel}>
                {phishing.enabled ? t("phishing.stateOn") : t("phishing.stateOff")}
              </span>
              <span className={styles.masterHint}>{t("phishing.masterHint")}</span>
            </span>
            <button
              type="button"
              role="switch"
              aria-checked={phishing.enabled}
              aria-label={t("phishing.masterLabel")}
              className={styles.bigSwitch}
              onClick={() => patch({ enabled: !phishing.enabled })}
            >
              <span className={styles.bigKnob} />
            </button>
          </div>
        </header>

        <p className={styles.intro}>{t("phishing.intro")}</p>

        {!phishing.enabled ? (
          <section className={`${styles.card} ${styles.off}`}>
            <svg
              className={styles.offArt}
              viewBox="0 0 64 64"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M10 20c0-6 5-10 11-10 4 0 7 2 9 5" />
              <path d="M30 15v26c0 6-4 10-10 10s-10-4-10-10" />
              <path d="M30 41c4 0 6 2 6 5" />
              <path d="M44 12l10 4v8c0 7-4 12-10 15-6-3-10-8-10-15v-8z" />
            </svg>
            <h2 className={styles.offTitle}>{t("phishing.offTitle")}</h2>
            <p className={styles.offHint}>{t("phishing.offHint")}</p>
            <button
              type="button"
              className={styles.primary}
              onClick={() => patch({ enabled: true })}
            >
              {t("phishing.turnOn")}
            </button>
          </section>
        ) : (
          <div className={styles.layout}>
            <div className={styles.main}>
              {/* Lookalike / Punycode */}
              <section className={styles.card}>
                <div className={styles.cardHead}>
                  <h2 className={styles.cardTitle}>{t("phishing.lookalikeTitle")}</h2>
                  <p className={styles.cardHint}>{t("phishing.lookalikeHint")}</p>
                </div>

                <div className={styles.modeRow}>
                  <span id="homoglyph-mode" className={styles.rowLabel}>
                    {t("phishing.modeLabel")}
                  </span>
                  <ModeSegment
                    value={phishing.homoglyphMode}
                    onChange={(mode) => patch({ homoglyphMode: mode })}
                    labelId="homoglyph-mode"
                  />
                  <span className={styles.modeDesc}>
                    {t(
                      phishing.homoglyphMode === "warn"
                        ? "phishing.modeWarnHint"
                        : "phishing.modeBlockHint",
                    )}
                  </span>
                </div>

                <div className={styles.block}>
                  <h3 className={styles.subTitle}>{t("phishing.brandsTitle")}</h3>
                  <p className={styles.subHint}>{t("phishing.brandsHint")}</p>
                  {GROUPS.map((group) => {
                    const inGroup = brands.filter((b) => b.group === group.id);
                    if (inGroup.length === 0) return null;
                    return (
                      <div key={group.id} className={styles.group}>
                        <span className={styles.groupLabel}>{t(group.labelKey)}</span>
                        <div className={styles.chips}>
                          {inGroup.map((brand) => {
                            const on = !disabled.has(brand.id);
                            return (
                              <button
                                key={brand.id}
                                type="button"
                                className={styles.chip}
                                data-on={on || undefined}
                                aria-pressed={on}
                                onClick={() => toggleBuiltin(brand.id, !on)}
                              >
                                <span className={styles.chipCheck}>{CHECK}</span>
                                {brand.name}
                              </button>
                            );
                          })}
                        </div>
                      </div>
                    );
                  })}
                </div>

                <div className={styles.block}>
                  <h3 className={styles.subTitle}>{t("phishing.customTitle")}</h3>
                  <p className={styles.subHint}>{t("phishing.customHint")}</p>
                  <div className={styles.addRow}>
                    <input
                      type="text"
                      className={styles.input}
                      value={draft}
                      placeholder={t("phishing.addBrandPlaceholder")}
                      aria-label={t("phishing.customTitle")}
                      onChange={(e) => setDraft(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          addBrand();
                        }
                      }}
                    />
                    <button type="button" className={styles.ghost} onClick={addBrand}>
                      {PLUS}
                      {t("phishing.addBrand")}
                    </button>
                  </div>
                  {phishing.brands.length === 0 ? (
                    <p className={styles.none}>{t("phishing.customNone")}</p>
                  ) : (
                    <div className={styles.chips}>
                      {phishing.brands.map((brand) => (
                        <span key={brand} className={styles.customChip}>
                          {brand}
                          <button
                            type="button"
                            className={styles.remove}
                            aria-label={t("phishing.removeBrand", { brand })}
                            onClick={() => removeBrand(brand)}
                          >
                            {CROSS}
                          </button>
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              </section>

              {/* NRD */}
              <section className={styles.card}>
                <div className={`${styles.cardHead} ${styles.cardHeadRow}`}>
                  <div>
                    <h2 className={styles.cardTitle}>{t("phishing.nrdTitle")}</h2>
                    <p className={styles.cardHint}>{t("phishing.nrdHint")}</p>
                  </div>
                  <Toggle
                    checked={phishing.nrdEnabled}
                    onChange={(on) => patch({ nrdEnabled: on })}
                    label={t("phishing.nrdEnableLabel")}
                  />
                </div>

                {phishing.nrdEnabled && (
                  <>
                    <div className={styles.modeRow}>
                      <span id="nrd-mode" className={styles.rowLabel}>
                        {t("phishing.modeLabel")}
                      </span>
                      <ModeSegment
                        value={phishing.nrdMode}
                        onChange={(mode) => patch({ nrdMode: mode })}
                        labelId="nrd-mode"
                      />
                      <span className={styles.modeDesc}>
                        {t(
                          phishing.nrdMode === "warn"
                            ? "phishing.modeWarnHint"
                            : "phishing.modeBlockHint",
                        )}
                      </span>
                    </div>

                    <div className={styles.block}>
                      <h3 className={styles.subTitle}>{t("phishing.nrdFeedsTitle")}</h3>
                      <p className={styles.subHint}>{t("phishing.nrdFeedsHint")}</p>
                    </div>
                    {nrdPresets.length === 0 ? (
                      <p className={styles.none}>{t("phishing.nrdNoFeeds")}</p>
                    ) : (
                      <ul className={styles.rows}>
                        {nrdPresets.map((preset) => (
                          <li key={preset.key} className={styles.feed}>
                            <div className={styles.feedText}>
                              <span className={styles.feedHead}>
                                <span className={styles.feedName}>
                                  {t(`phishing.feed.${preset.key}.name` as MessageKey)}
                                </span>
                                {preset.recommended && (
                                  <span className={styles.tag} title={t("lists.recommendedHint")}>
                                    {t("lists.recommended")}
                                  </span>
                                )}
                              </span>
                              <span className={styles.feedDesc}>
                                {t(`phishing.feed.${preset.key}.desc` as MessageKey)}
                              </span>
                              {(preset.active || preset.enabled) && (
                                <span
                                  className={styles.feedStatus}
                                  data-state={feedState(subs, preset.key)}
                                >
                                  {feedStatusText(subs, preset.key, t, locale)}
                                </span>
                              )}
                            </div>
                            <Toggle
                              checked={preset.active && preset.enabled}
                              onChange={(on) => togglePreset(preset.key, on)}
                              label={preset.name}
                            />
                          </li>
                        ))}
                      </ul>
                    )}
                  </>
                )}
              </section>
            </div>

            <aside className={styles.aside}>
              <section className={styles.card}>
                <div className={styles.cardHead}>
                  <h2 className={styles.cardTitle}>{t("phishing.recentTitle")}</h2>
                </div>
                {hits.length === 0 ? (
                  <div className={styles.quiet}>
                    <span className={styles.quietMark}>{CHECK}</span>
                    <p>{t("phishing.recentNone")}</p>
                  </div>
                ) : (
                  <ol className={styles.rows}>
                    {hits.map((row, index) => {
                      const flag = row.phishing!;
                      const kind =
                        flag.kind === "lookalike"
                          ? t("phishing.kindLookalike")
                          : flag.kind === "punycode"
                            ? t("phishing.kindPunycode")
                            : t("phishing.kindNrd");
                      return (
                        <li key={`${row.at_ms}-${index}`} className={styles.hit}>
                          <span className={styles.hitName} title={row.name}>
                            {displayName(row.name)}
                          </span>
                          <span className={styles.hitMeta}>
                            <span className={styles.hitTime}>{timeFmt.format(row.at_ms)}</span>
                            <span className={styles.hitKind}>
                              {flag.brand ? `${kind}, ${flag.brand}` : kind}
                            </span>
                          </span>
                          <span
                            className={styles.hitBadge}
                            data-mode={flag.blocked ? "block" : "warn"}
                          >
                            {flag.blocked ? t("phishing.badgeBlock") : t("phishing.badgeWarn")}
                          </span>
                        </li>
                      );
                    })}
                  </ol>
                )}
              </section>

              <section className={styles.card}>
                <div className={styles.optRow}>
                  <span className={styles.optText}>
                    <span className={styles.optLabel}>{t("phishing.alertLabel")}</span>
                    <span className={styles.optHint}>
                      {hasWebhook ? t("phishing.alertHint") : t("phishing.alertNeedsWebhook")}
                    </span>
                  </span>
                  <Toggle
                    checked={onPhishing}
                    onChange={setAlert}
                    disabled={!hasWebhook}
                    label={t("phishing.alertLabel")}
                  />
                </div>
              </section>
            </aside>
          </div>
        )}
      </div>
    </WriteGuard>
  );
}
