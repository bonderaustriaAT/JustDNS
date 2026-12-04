import { useEffect, useMemo, useState, type ReactNode } from "react";

import { Toggle } from "../components/Toggle";
import { ApiError, api, type Service } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { SERVICE_LOGOS } from "../lib/serviceLogos";
import { useAuth } from "../state/auth";
import styles from "./BlockedServices.module.css";

/** The catalogue categories in the order the filter shows them. */
const CATEGORY_ORDER = ["social", "video", "messaging", "gaming", "music"] as const;

/** Fill `{name}` slots of a template with bold values. */
function rich(template: string, vars: Record<string, ReactNode>): ReactNode[] {
  return template
    .split(/\{(\w+)\}/g)
    .map((part, i) => (i % 2 === 1 ? <b key={i}>{vars[part] ?? part}</b> : part));
}

/** The glyph for a service without a bundled logo: its first letter. */
function initial(name: string): string {
  for (const ch of name) {
    if (/\p{L}|\p{N}/u.test(ch)) return ch.toUpperCase();
  }
  return "·";
}

/** One service tile: monochrome logo, name, category and the global switch. A
 *  blocked service gets a red mark on its logo and a red state line. */
function ServiceCard({
  service,
  pending,
  canEdit,
  onToggle,
}: {
  service: Service;
  pending: boolean;
  canEdit: boolean;
  onToggle: (on: boolean) => void;
}) {
  const { t } = useI18n();
  const logo = SERVICE_LOGOS[service.id];
  return (
    <article
      className={styles.card}
      data-active={service.globalOn || undefined}
      data-pending={pending || undefined}
    >
      <span className={styles.glyph} aria-hidden="true">
        {logo ? (
          <svg className={styles.logo} viewBox="0 0 24 24" aria-hidden="true">
            <path d={logo.path} fill="currentColor" />
          </svg>
        ) : (
          initial(service.name)
        )}
        <span className={styles.glyphBlock} />
      </span>
      <div className={styles.cardText}>
        <h3 className={styles.cardTitle} title={service.name}>
          {service.name}
        </h3>
        <span className={styles.cardState}>
          {service.globalOn
            ? t("blockedServices.stateBlocked")
            : t(`serviceCategory.${service.category}` as MessageKey)}
        </span>
      </div>
      <Toggle
        label={t("blockedServices.toggleAria", { name: service.name })}
        checked={service.globalOn}
        disabled={pending || !canEdit}
        onChange={onToggle}
      />
    </article>
  );
}

/** The global blockable-services catalogue: an admin sets which services are
 *  blocked by default for everyone. Per-scope exceptions live in the device,
 *  group and schedule editors. */
export function BlockedServices() {
  const { t } = useI18n();
  const { isAdmin, isPrimary } = useAuth();
  const [services, setServices] = useState<Service[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [filter, setFilter] = useState<string>("all");
  const [search, setSearch] = useState("");

  useEffect(() => {
    const controller = new AbortController();
    api
      .services(controller.signal)
      .then(setServices)
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(t("blockedServices.loadFailed"));
      });
    return () => controller.abort();
  }, [t]);

  async function toggle(service: Service) {
    setPending((prev) => new Set(prev).add(service.id));
    setError(null);
    try {
      setServices(await api.setService(service.id, !service.globalOn));
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 403
          ? t("common.readOnly")
          : t("common.saveFailed"),
      );
    } finally {
      setPending((prev) => {
        const next = new Set(prev);
        next.delete(service.id);
        return next;
      });
    }
  }

  // Chips from the categories actually present, each with its count; "Alle" leads.
  const filterChips = useMemo(() => {
    if (!services) return [];
    const counts = services.reduce<Record<string, number>>((acc, service) => {
      acc[service.category] = (acc[service.category] ?? 0) + 1;
      return acc;
    }, {});
    return [
      {
        key: "all",
        label: t("blockedServices.filterAll"),
        count: services.length,
      },
      ...CATEGORY_ORDER.filter((category) => counts[category]).map((category) => ({
        key: category,
        label: t(`serviceCategory.${category}` as MessageKey),
        count: counts[category],
      })),
    ];
  }, [services, t]);

  if (!services) {
    return (
      <div className={styles.page}>
        <header className={styles.head}>
          <div className={styles.headText}>
            <h1 className={styles.title}>{t("blockedServices.title")}</h1>
            <p className={styles.say} role={error ? "alert" : undefined}>
              {error ?? t("common.loading")}
            </p>
          </div>
        </header>
      </div>
    );
  }

  const needle = search.trim().toLowerCase();
  const visible = services.filter(
    (service) =>
      (filter === "all" || service.category === filter) &&
      (needle === "" || service.name.toLowerCase().includes(needle)),
  );
  const onCount = services.filter((service) => service.globalOn).length;
  const canEdit = isAdmin && isPrimary;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>{t("blockedServices.title")}</h1>
          <p className={styles.say}>
            {onCount === 0
              ? t("blockedServices.sayNone", { total: services.length })
              : rich(t("blockedServices.summary"), {
                  n: onCount,
                  total: services.length,
                })}
          </p>
          <p className={styles.lead}>{t("blockedServices.hint")}</p>
        </div>
      </header>

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      <div className={styles.controls}>
        <div className={styles.filters} role="tablist" aria-label={t("blockedServices.filterAria")}>
          {filterChips.map((chip) => (
            <button
              key={chip.key}
              type="button"
              role="tab"
              aria-selected={filter === chip.key}
              className={styles.filter}
              data-active={filter === chip.key || undefined}
              onClick={() => setFilter(chip.key)}
            >
              {chip.label}
              <span className={styles.filterCount}>{chip.count}</span>
            </button>
          ))}
        </div>
        <label className={styles.searchField}>
          <svg
            className={styles.searchIcon}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            aria-hidden="true"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="M16.5 16.5L21 21" />
          </svg>
          <input
            type="search"
            className={styles.search}
            placeholder={t("blockedServices.search")}
            aria-label={t("blockedServices.searchAria")}
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
        </label>
      </div>

      {visible.length === 0 ? (
        <div className={styles.empty}>
          <svg
            className={styles.emptyArt}
            viewBox="0 0 64 64"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            aria-hidden="true"
          >
            <rect x="8" y="8" width="20" height="20" rx="6" />
            <rect x="36" y="8" width="20" height="20" rx="6" strokeDasharray="3 4" />
            <rect x="8" y="36" width="20" height="20" rx="6" strokeDasharray="3 4" />
            <circle cx="45" cy="45" r="8" />
            <path d="M51 51l6 6" />
          </svg>
          <p className={styles.emptyTitle}>{t("blockedServices.empty")}</p>
          <button
            type="button"
            className={styles.ghost}
            onClick={() => {
              setSearch("");
              setFilter("all");
            }}
          >
            {t("blockedServices.reset")}
          </button>
        </div>
      ) : (
        <div className={styles.cards}>
          {visible.map((service) => (
            <ServiceCard
              key={service.id}
              service={service}
              pending={pending.has(service.id)}
              canEdit={canEdit}
              onToggle={() => toggle(service)}
            />
          ))}
        </div>
      )}
    </div>
  );
}
