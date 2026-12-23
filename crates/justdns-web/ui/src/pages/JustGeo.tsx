import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { NavLink } from "react-router-dom";

import { Toggle } from "../components/Toggle";
import { WorldMap, type MapCountry } from "../components/WorldMap";
import { WriteGuard } from "../components/WriteGuard";
import {
  api,
  DEFAULT_MODULES,
  type GeoDbStatus,
  type JustGeoModuleSettings,
  type ModulesSettings,
} from "../lib/api";
import { countryName, flagEmoji } from "../lib/geo";
import { useI18n } from "../lib/i18n";
import { useSettings } from "../state/settings";
import styles from "./JustGeo.module.css";

const SAVE_DEBOUNCE_MS = 400;

const THREAT_PRESETS: { key: string; labelKey: string; countries: string[] }[] = [
  {
    key: "threats",
    labelKey: "justgeo.presetThreats",
    countries: ["RU", "CN", "IR", "KP"],
  },
  {
    key: "restricted",
    labelKey: "justgeo.presetRestricted",
    countries: ["BY", "SY", "CU", "VE", "MM"],
  },
  {
    key: "dach-eu",
    labelKey: "justgeo.presetDachEu",
    countries: [
      "AT", "DE", "CH", "BE", "BG", "HR", "CY", "CZ", "DK", "EE",
      "FI", "FR", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT",
      "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
    ],
  },
];

const CDN_DEFAULTS: { asn: number; name: string }[] = [
  { asn: 13335, name: "Cloudflare" },
  { asn: 15169, name: "Google" },
  { asn: 20940, name: "Akamai" },
  { asn: 16509, name: "Amazon CloudFront" },
  { asn: 8075, name: "Microsoft Azure" },
];

function normalize(codes: string[]): string[] {
  return [...new Set(codes.map((c) => c.toUpperCase()))].sort();
}

export function JustGeo() {
  const { t, locale } = useI18n();
  const { settings, loaded, update } = useSettings();
  const [search, setSearch] = useState("");
  const [dbStatus, setDbStatus] = useState<GeoDbStatus | null>(null);
  const [reloading, setReloading] = useState(false);
  const [listExpanded, setListExpanded] = useState(false);
  const saveTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    const ac = new AbortController();
    api.geoDbStatus(ac.signal).then(setDbStatus).catch(() => {});
    return () => ac.abort();
  }, []);

  useEffect(() => () => {
    if (saveTimer.current !== undefined) window.clearTimeout(saveTimer.current);
  }, []);

  const geo: JustGeoModuleSettings = settings.modules?.justGeo ?? {
    enabled: false,
    blockedCountries: [],
    allowCountries: [],
    allowAsns: [],
  };
  const moduleOn = geo.enabled;
  const blocked = useMemo(() => new Set(geo.blockedCountries.map((c) => c.toUpperCase())), [geo.blockedCountries]);

  const scheduleSave = useCallback(
    (next: Partial<JustGeoModuleSettings>) => {
      if (saveTimer.current !== undefined) window.clearTimeout(saveTimer.current);
      saveTimer.current = window.setTimeout(() => {
        api
          .patchSettings((current) => {
            const m = current.modules ?? DEFAULT_MODULES;
            const currentGeo = m.justGeo ?? geo;
            return {
              ...current,
              modules: { ...m, justGeo: { ...currentGeo, ...next } } as typeof m,
            };
          })
          .catch(() => {});
      }, SAVE_DEBOUNCE_MS);
    },
    [geo],
  );

  const patch = useCallback(
    (partial: Partial<JustGeoModuleSettings>) => {
      const next = {
        ...(settings.modules ?? DEFAULT_MODULES),
        justGeo: { ...geo, ...partial },
      } as ModulesSettings;
      update("modules", next);
      scheduleSave(partial);
    },
    [geo, settings.modules, update, scheduleSave],
  );

  const toggleEnabled = useCallback(
    (on: boolean) => patch({ enabled: on }),
    [patch],
  );

  const toggleCountry = useCallback(
    (code: string) => {
      const upper = code.toUpperCase();
      const next = blocked.has(upper)
        ? geo.blockedCountries.filter((c) => c.toUpperCase() !== upper)
        : [...geo.blockedCountries, upper];
      patch({ blockedCountries: normalize(next) });
    },
    [blocked, geo.blockedCountries, patch],
  );

  const isPresetActive = useCallback(
    (preset: typeof THREAT_PRESETS[number]) => {
      if (preset.key === "dach-eu") {
        const shouldBlock = ALL_COUNTRY_CODES.filter(
          (c) => !preset.countries.includes(c),
        );
        return shouldBlock.every((c) => blocked.has(c));
      }
      return preset.countries.every((c) => blocked.has(c));
    },
    [blocked],
  );

  const togglePreset = useCallback(
    (preset: typeof THREAT_PRESETS[number]) => {
      const active = isPresetActive(preset);
      if (active) {
        if (preset.key === "dach-eu") {
          const toRemove = new Set(
            ALL_COUNTRY_CODES.filter((c) => !preset.countries.includes(c)),
          );
          patch({
            blockedCountries: normalize(
              geo.blockedCountries.filter((c) => !toRemove.has(c)),
            ),
          });
        } else {
          const toRemove = new Set(preset.countries);
          patch({
            blockedCountries: normalize(
              geo.blockedCountries.filter((c) => !toRemove.has(c)),
            ),
          });
        }
      } else {
        if (preset.key === "dach-eu") {
          const allOther = ALL_COUNTRY_CODES.filter(
            (c) => !preset.countries.includes(c),
          );
          patch({ blockedCountries: normalize([...geo.blockedCountries, ...allOther]) });
        } else {
          patch({
            blockedCountries: normalize([...geo.blockedCountries, ...preset.countries]),
          });
        }
      }
    },
    [geo.blockedCountries, blocked, patch, isPresetActive],
  );

  const removeCountry = useCallback(
    (code: string) => {
      patch({
        blockedCountries: geo.blockedCountries.filter(
          (c) => c.toUpperCase() !== code.toUpperCase(),
        ),
      });
    },
    [geo.blockedCountries, patch],
  );

  const clearAll = useCallback(() => {
    patch({ blockedCountries: [] });
  }, [patch]);

  const mapCountries: MapCountry[] = useMemo(
    () =>
      geo.blockedCountries.map((code) => ({
        code: code.toLowerCase(),
        contacts: 1,
      })),
    [geo.blockedCountries],
  );

  const allCountriesSorted = useMemo(
    () =>
      ALL_COUNTRY_CODES.slice()
        .sort((a, b) => countryName(a, locale).localeCompare(countryName(b, locale))),
    [locale],
  );

  const filteredCountries = useMemo(() => {
    const q = search.trim().toLowerCase();
    return allCountriesSorted.filter((code) => {
      if (!q) return true;
      const name = countryName(code, locale).toLowerCase();
      return name.includes(q) || code.toLowerCase().includes(q);
    });
  }, [search, allCountriesSorted, locale]);

  const handleMapClick = useCallback(
    (code: string | null) => {
      if (code) toggleCountry(code);
    },
    [toggleCountry],
  );

  const nf = useMemo(() => new Intl.NumberFormat(locale), [locale]);

  return (
    <WriteGuard>
      <div className={styles.page}>
        {/* Header */}
        <div className={styles.head}>
          <div className={styles.headText}>
            <h1 className={styles.title}>{t("justgeo.title")}</h1>
            <p className={styles.say}>{t("justgeo.subtitle")}</p>
          </div>
          <div className={styles.master} data-on={moduleOn || undefined}>
            <div className={styles.masterText}>
              <span className={styles.masterLabel}>
                {t(moduleOn ? "justgeo.statusOn" : "justgeo.statusOff")}
              </span>
              <span className={styles.masterHint}>
                {t("justgeo.masterHint")}
              </span>
            </div>
            <Toggle
              checked={moduleOn}
              onChange={toggleEnabled}
              label={t("justgeo.toggleLabel")}
            />
          </div>
        </div>

        {loaded && !moduleOn ? (
          <div className={styles.notice} role="status">
            <p>{t("justgeo.moduleOff")}</p>
            <NavLink to="/module" className={styles.noticeLink}>
              {t("justgeo.moduleOffLink")}
            </NavLink>
          </div>
        ) : null}

        {moduleOn ? (
          <>
            {/* Map */}
            <section className={styles.card}>
              <div className={styles.cardHead}>
                <h2 className={styles.cardTitle}>{t("justgeo.mapTitle")}</h2>
                <p className={styles.cardHint}>{t("justgeo.mapHint")}</p>
              </div>
              <div className={styles.mapWrap} style={{ "--map-hot-override": "var(--danger)" } as React.CSSProperties}>
                <WorldMap
                  countries={mapCountries}
                  max={1}
                  selected={null}
                  onSelect={handleMapClick}
                  locale={locale}
                  t={t}
                  nf={nf}
                  allClickable
                  hideLegend
                />
              </div>
            </section>

            {/* Presets */}
            <section className={styles.card}>
              <div className={styles.cardHead}>
                <h2 className={styles.cardTitle}>{t("justgeo.presetsTitle")}</h2>
                <p className={styles.cardHint}>{t("justgeo.presetsHint")}</p>
              </div>
              <div className={styles.cardBody}>
                <div className={styles.presetGrid}>
                  {THREAT_PRESETS.map((preset) => {
                    const active = isPresetActive(preset);
                    return (
                      <button
                        key={preset.key}
                        type="button"
                        className={styles.presetCard}
                        data-active={active || undefined}
                        onClick={() => togglePreset(preset)}
                      >
                        <span className={styles.presetHeader}>
                          <span className={styles.presetName}>
                            {t(preset.labelKey as any)}
                          </span>
                          <span className={styles.presetToggle} data-on={active || undefined}>
                            {active ? t("justgeo.presetActive") : t("justgeo.presetInactive")}
                          </span>
                        </span>
                        <span className={styles.presetDesc}>
                          {t(`justgeo.presetDesc.${preset.key}` as any)}
                        </span>
                        <span className={styles.presetFlags}>
                          {preset.countries.slice(0, 8).map((c) => (
                            <span key={c} title={countryName(c, locale)}>
                              {flagEmoji(c)}
                            </span>
                          ))}
                          {preset.countries.length > 8 ? (
                            <span className={styles.presetMore}>
                              +{preset.countries.length - 8}
                            </span>
                          ) : null}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            </section>

            {/* Country list */}
            <section className={styles.card}>
              <div className={styles.cardHead}>
                <div className={styles.cardHeadRow}>
                  <div>
                    <h2 className={styles.cardTitle}>
                      {t("justgeo.countriesTitle")}
                    </h2>
                    <p className={styles.cardHint}>
                      {t("justgeo.countriesHint", {
                        count: String(geo.blockedCountries.length),
                      })}
                    </p>
                  </div>
                  <div className={styles.countryActions}>
                    {geo.blockedCountries.length > 0 ? (
                      <button
                        type="button"
                        className={styles.clearBtn}
                        onClick={clearAll}
                      >
                        {t("justgeo.clearAll")}
                      </button>
                    ) : null}
                    <button
                      type="button"
                      className={styles.expandBtn}
                      onClick={() => setListExpanded(!listExpanded)}
                      aria-expanded={listExpanded}
                    >
                      {listExpanded ? t("justgeo.collapseList") : t("justgeo.expandList")}
                    </button>
                  </div>
                </div>
              </div>

              {/* Blocked tags (always visible) */}
              {geo.blockedCountries.length > 0 ? (
                <div className={styles.cardBody}>
                  <div className={styles.tags}>
                    {geo.blockedCountries.map((code) => (
                      <span key={code} className={styles.tag}>
                        <span>{flagEmoji(code)}</span>
                        <span>{countryName(code, locale)}</span>
                        <button
                          type="button"
                          className={styles.tagRemove}
                          aria-label={`${t("justgeo.remove")} ${countryName(code, locale)}`}
                          onClick={() => removeCountry(code)}
                        >
                          ×
                        </button>
                      </span>
                    ))}
                  </div>
                </div>
              ) : null}

              {/* Expandable full list */}
              {listExpanded ? (
                <div className={styles.cardBody}>
                  <div className={styles.searchWrap}>
                    <input
                      type="search"
                      className={styles.searchInput}
                      placeholder={t("justgeo.searchPlaceholder")}
                      value={search}
                      onChange={(e) => setSearch(e.target.value)}
                    />
                  </div>
                  <div className={styles.countryList}>
                    {filteredCountries.map((code) => {
                      const isBlocked = blocked.has(code);
                      return (
                        <button
                          key={code}
                          type="button"
                          className={styles.countryRow}
                          data-blocked={isBlocked || undefined}
                          onClick={() => toggleCountry(code)}
                        >
                          <span className={styles.countryFlag}>{flagEmoji(code)}</span>
                          <span className={styles.countryName}>{countryName(code, locale)}</span>
                          <span className={styles.countryCode}>{code}</span>
                          <span
                            className={styles.countryStatus}
                            data-blocked={isBlocked || undefined}
                          >
                            {isBlocked ? t("justgeo.blocked") : t("justgeo.allowed")}
                          </span>
                        </button>
                      );
                    })}
                    {filteredCountries.length === 0 ? (
                      <p className={styles.emptyHint}>{t("justgeo.noResults")}</p>
                    ) : null}
                  </div>
                </div>
              ) : null}
            </section>

            {/* CDN protection */}
            <section className={styles.card}>
              <div className={styles.cardHead}>
                <h2 className={styles.cardTitle}>{t("justgeo.cdnTitle")}</h2>
                <p className={styles.cardHint}>{t("justgeo.cdnHint")}</p>
              </div>
              <div className={styles.cardBody}>
                <div className={styles.cdnBanner}>
                  <span className={styles.cdnIcon} aria-hidden="true">🛡</span>
                  <span>{t("justgeo.cdnProtected")}</span>
                </div>
                <div className={styles.tags}>
                  {CDN_DEFAULTS.map((cdn) => (
                    <span key={cdn.asn} className={styles.cdnTag}>
                      <span>{cdn.name}</span>
                      <span className={styles.cdnAsn}>AS{cdn.asn}</span>
                    </span>
                  ))}
                </div>
              </div>
            </section>

            {/* GeoIP Database Status */}
            {dbStatus ? (
              <section className={styles.card}>
                <div className={styles.cardHead}>
                  <h2 className={styles.cardTitle}>{t("justgeo.dbTitle")}</h2>
                  <p className={styles.cardHint}>{t("justgeo.dbHint")}</p>
                </div>
                <div className={styles.cardBody}>
                  <div className={styles.dbRow}>
                    <span className={styles.dbLabel}>{t("justgeo.dbStatus")}</span>
                    <span
                      className={styles.dbBadge}
                      data-ok={dbStatus.available && !dbStatus.stale ? "" : undefined}
                      data-warn={dbStatus.stale ? "" : undefined}
                      data-off={!dbStatus.available ? "" : undefined}
                    >
                      {dbStatus.available
                        ? dbStatus.stale
                          ? t("justgeo.dbStale")
                          : t("justgeo.dbOk")
                        : t("justgeo.dbUnavailable")}
                    </span>
                  </div>
                  {dbStatus.fileAgeDays != null ? (
                    <div className={styles.dbRow}>
                      <span className={styles.dbLabel}>{t("justgeo.dbAge")}</span>
                      <span>
                        {t("justgeo.dbAgeDays", { n: String(dbStatus.fileAgeDays) })}
                      </span>
                    </div>
                  ) : null}
                  {dbStatus.lastError ? (
                    <div className={styles.dbRow}>
                      <span className={styles.dbLabel}>{t("justgeo.dbError")}</span>
                      <span className={styles.dbError}>{dbStatus.lastError}</span>
                    </div>
                  ) : null}
                  <button
                    type="button"
                    className={styles.reloadBtn}
                    disabled={reloading}
                    onClick={() => {
                      setReloading(true);
                      api
                        .geoDbReload()
                        .then(() => api.geoDbStatus())
                        .then(setDbStatus)
                        .catch(() => {})
                        .finally(() => setReloading(false));
                    }}
                  >
                    {reloading ? t("justgeo.dbReloading") : t("justgeo.dbReload")}
                  </button>
                </div>
              </section>
            ) : null}
          </>
        ) : null}
      </div>
    </WriteGuard>
  );
}

const ALL_COUNTRY_CODES = [
  "AD","AE","AF","AG","AI","AL","AM","AO","AQ","AR","AS","AT","AU","AW","AX",
  "AZ","BA","BB","BD","BE","BF","BG","BH","BI","BJ","BL","BM","BN","BO","BQ",
  "BR","BS","BT","BV","BW","BY","BZ","CA","CC","CD","CF","CG","CH","CI","CK",
  "CL","CM","CN","CO","CR","CU","CV","CW","CX","CY","CZ","DE","DJ","DK","DM",
  "DO","DZ","EC","EE","EG","EH","ER","ES","ET","FI","FJ","FK","FM","FO","FR",
  "GA","GB","GD","GE","GF","GG","GH","GI","GL","GM","GN","GP","GQ","GR","GS",
  "GT","GU","GW","GY","HK","HM","HN","HR","HT","HU","ID","IE","IL","IM","IN",
  "IO","IQ","IR","IS","IT","JE","JM","JO","JP","KE","KG","KH","KI","KM","KN",
  "KP","KR","KW","KY","KZ","LA","LB","LC","LI","LK","LR","LS","LT","LU","LV",
  "LY","MA","MC","MD","ME","MF","MG","MH","MK","ML","MM","MN","MO","MP","MQ",
  "MR","MS","MT","MU","MV","MW","MX","MY","MZ","NA","NC","NE","NF","NG","NI",
  "NL","NO","NP","NR","NU","NZ","OM","PA","PE","PF","PG","PH","PK","PL","PM",
  "PN","PR","PS","PT","PW","PY","QA","RE","RO","RS","RU","RW","SA","SB","SC",
  "SD","SE","SG","SH","SI","SK","SL","SM","SN","SO","SR","SS","ST","SV","SX",
  "SY","SZ","TC","TD","TF","TG","TH","TJ","TK","TL","TM","TN","TO","TR","TT",
  "TV","TW","TZ","UA","UG","UM","US","UY","UZ","VA","VC","VE","VG","VI","VN",
  "VU","WF","WS","YE","YT","ZA","ZM","ZW",
];
