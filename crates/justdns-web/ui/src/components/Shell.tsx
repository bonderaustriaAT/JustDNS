import { Link, NavLink, useLocation } from "react-router-dom";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { useAuth } from "../state/auth";
import { ACCOUNT_CHANGED, api, type AccountInfo, type Role } from "../lib/api";
import { useJustHomeAvailable } from "../lib/home";
import { ICONS } from "../lib/icons";
import { LANGS, useI18n } from "../lib/i18n";
import { DiscordLink } from "./DiscordLink";
import type { MessageKey } from "../lib/messages";
import { focusFirst, trapTab } from "../lib/focus";
import { useTheme } from "../lib/theme";
import { ThemePicker } from "./ThemePicker";
import { useSettings } from "../state/settings";
import { FeatureGuide } from "./FeatureGuide";
import { InstallBanner } from "./InstallBanner";
import { RestartBanner } from "./RestartBanner";
import { UpdateBanner } from "./UpdateBanner";
import styles from "./Shell.module.css";

type Page = {
  to: string;
  icon: string;
  labelKey: MessageKey;
  end?: boolean;
  badge?: number;
};

type Area = {
  key: string;
  labelKey: MessageKey;
  icon: string;
  /** Path prefixes that belong to this area (first page is the landing). */
  pages: Page[];
  extra?: string[];
};

/** Visible areas and their pages for the signed-in role and active modules. */
function useAreas(): Area[] {
  const { isAdmin } = useAuth();
  const { settings } = useSettings();
  const cfOn = settings.modules?.conditionalForwarding?.enabled ?? false;
  const homeOn =
    useJustHomeAvailable() === true && (settings.modules?.justHome?.enabled ?? false);
  const portOn = settings.modules?.justPort?.enabled ?? false;
  const zoneOn = settings.modules?.justZone?.enabled ?? false;
  const connectOn = settings.modules?.justConnect?.enabled ?? false;
  const acmeOn = settings.modules?.justAcme?.enabled ?? false;
  const dhcpOn = settings.modules?.justDhcp?.enabled ?? false;
  const speedOn = settings.modules?.justSpeed?.enabled ?? false;
  const geoOn = settings.modules?.justGeo?.enabled ?? false;

  const admin = <T,>(item: T): T[] => (isAdmin ? [item] : []);

  const areas: Area[] = [
    {
      key: "overview",
      labelKey: "nav.overview",
      icon: "overview",
      pages: [{ to: "/", icon: "overview", labelKey: "nav.overview", end: true }],
    },
    {
      key: "log",
      labelKey: "nav.log",
      icon: "log",
      pages: [{ to: "/protokoll", icon: "log", labelKey: "nav.log" }],
    },
    {
      key: "stats",
      labelKey: "nav.stats",
      icon: "stats",
      pages: [{ to: "/statistik", icon: "stats", labelKey: "nav.stats" }],
    },
    {
      key: "lists",
      labelKey: "nav.lists",
      icon: "lists",
      pages: [
        { to: "/listen/url", icon: "listUrl", labelKey: "nav.listsUrl" },
        { to: "/listen/fertige", icon: "listPresets", labelKey: "nav.listsPresets" },
      ],
      extra: ["/listen"],
    },
    {
      key: "devices",
      labelKey: "nav.devices",
      icon: "devices",
      pages: [
        { to: "/geraete", icon: "devices", labelKey: "nav.devices" },
        { to: "/zeitplaene", icon: "schedules", labelKey: "nav.schedules" },
        { to: "/rewrites", icon: "rewrites", labelKey: "nav.rewrites" },
        ...(cfOn
          ? [{ to: "/conditional-forwarding", icon: "forwarding", labelKey: "nav.forwarding" as MessageKey }]
          : []),
      ],
    },
    {
      key: "protection",
      labelKey: "nav.sectionProtection",
      icon: "privacy",
      pages: [
        { to: "/privatsphaere", icon: "privacy", labelKey: "nav.privacy" },
        { to: "/dnssec", icon: "dnssec", labelKey: "nav.dnssec" },
        { to: "/phishing", icon: "phishing", labelKey: "nav.phishing" },
        ...admin<Page>({ to: "/dienste", icon: "services", labelKey: "nav.services" }),
      ],
    },
    {
      key: "settings",
      labelKey: "nav.settings",
      icon: "settings",
      pages: [
        { to: "/einstellungen", icon: "settings", labelKey: "nav.settings" },
        ...admin<Page>({ to: "/zustand", icon: "health", labelKey: "nav.health" }),
        ...admin<Page>({ to: "/ha", icon: "ha", labelKey: "nav.ha" }),
        ...admin<Page>({ to: "/zertifikate", icon: "certs", labelKey: "nav.certs" }),
        ...admin<Page>({ to: "/benutzer", icon: "users", labelKey: "nav.users" }),
        ...admin<Page>({ to: "/berichte", icon: "reports", labelKey: "nav.reports" }),
        ...admin<Page>({ to: "/system", icon: "system", labelKey: "nav.systemLogs" }),
        ...admin<Page>({ to: "/audit", icon: "audit", labelKey: "nav.audit" }),
        ...admin<Page>({ to: "/uebernahme", icon: "import", labelKey: "nav.import" }),
      ],
      extra: ["/konto"],
    },
    {
      key: "modules",
      labelKey: "nav.modules",
      icon: "modules",
      pages: [
        ...admin<Page>({ to: "/module", icon: "modules", labelKey: "nav.modulesOverview" }),
        ...(homeOn ? [{ to: "/justhome", icon: "justhome", labelKey: "nav.justhome" as MessageKey }] : []),
        ...(portOn ? [{ to: "/justport", icon: "justport", labelKey: "nav.justport" as MessageKey }] : []),
        ...(zoneOn ? [{ to: "/justzone", icon: "justzone", labelKey: "nav.justzone" as MessageKey }] : []),
        ...(connectOn ? [{ to: "/justconnect", icon: "justconnect", labelKey: "nav.justconnect" as MessageKey }] : []),
        ...(acmeOn ? admin<Page>({ to: "/justacme", icon: "justacme", labelKey: "nav.justacme" }) : []),
        ...(dhcpOn ? [{ to: "/justdhcp", icon: "justdhcp", labelKey: "nav.justdhcp" as MessageKey }] : []),
        ...(speedOn ? [{ to: "/justspeed", icon: "justspeed", labelKey: "nav.justspeed" as MessageKey }] : []),
        ...(geoOn ? [{ to: "/justgeo", icon: "justgeo", labelKey: "nav.justgeo" as MessageKey }] : []),
      ],
    },
  ];
  return areas.filter((area) => area.pages.length > 0);
}

function matches(path: string, prefix: string, end?: boolean): boolean {
  if (end) return path === prefix;
  return path === prefix || path.startsWith(`${prefix}/`);
}

function areaOf(areas: Area[], path: string): Area | undefined {
  return areas.find(
    (area) =>
      area.pages.some((page) => matches(path, page.to, page.end)) ||
      (area.extra ?? []).some((prefix) => matches(path, prefix)),
  );
}

function Badge({ count }: { count?: number }) {
  if (!count) return null;
  return (
    <span className={styles.badge} aria-label={`${count}`}>
      {count > 99 ? "99+" : count}
    </span>
  );
}

/** Pill navigation with a sliding thumb under the active area. */
function Capsules({ areas, active }: { areas: Area[]; active?: Area }) {
  const { t } = useI18n();
  const ref = useRef<HTMLElement>(null);
  const [thumb, setThumb] = useState<{ x: number; w: number } | null>(null);

  useLayoutEffect(() => {
    const nav = ref.current;
    if (!nav) return;
    const measure = () => {
      const link = nav.querySelector<HTMLElement>("[data-current]");
      setThumb(link ? { x: link.offsetLeft, w: link.offsetWidth } : null);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(nav);
    document.fonts?.ready.then(measure).catch(() => undefined);
    return () => observer.disconnect();
  }, [active?.key, areas.length]);

  return (
    <nav className={styles.caps} ref={ref} aria-label={t("nav.primary")}>
      <span
        className={styles.capsThumb}
        aria-hidden="true"
        style={thumb ? { transform: `translateX(${thumb.x}px)`, width: thumb.w } : { opacity: 0 }}
      />
      {areas.map((area) => {
        const current = area.key === active?.key;
        const badge = area.pages.reduce((sum, page) => sum + (page.badge ?? 0), 0);
        return (
          <NavLink
            key={area.key}
            to={area.pages[0].to}
            end={area.pages[0].end}
            className={styles.capLink}
            data-current={current || undefined}
            aria-current={current ? "page" : undefined}
          >
            {t(area.labelKey)}
            <Badge count={badge} />
          </NavLink>
        );
      })}
    </nav>
  );
}

/** Sub-pages of the active area, as a quiet row under the top bar. */
function SectionTabs({ area }: { area?: Area }) {
  const { t } = useI18n();
  if (!area || area.pages.length < 2) return null;
  return (
    <nav className={styles.sectionTabs} aria-label={t("nav.sectionTabs")}>
      {area.pages.map((page) => (
        <NavLink
          key={page.to}
          to={page.to}
          end={page.end}
          className={({ isActive }) => (isActive ? styles.sectionTabActive : styles.sectionTab)}
        >
          <span className={styles.sectionTabIcon}>{ICONS[page.icon]}</span>
          {t(page.labelKey)}
          <Badge count={page.badge} />
        </NavLink>
      ))}
    </nav>
  );
}

/** Closes a popup on outside click, Escape and navigation. */
function usePopup() {
  const location = useLocation();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => setOpen(false), [location.pathname]);
  useEffect(() => {
    if (!open) return;
    function onPointer(event: PointerEvent) {
      if (ref.current && !ref.current.contains(event.target as Node)) setOpen(false);
    }
    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      // Focus inside: back to the trigger.
      const root = ref.current;
      if (root?.contains(document.activeElement)) root.querySelector<HTMLElement>("button")?.focus();
      setOpen(false);
    }
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return { open, setOpen, ref };
}

function LangSwitch() {
  const { lang, setLang, t } = useI18n();
  return (
    <div className={styles.langSwitch} role="group" aria-label={t("lang.label")}>
      {LANGS.map((code) => (
        <button
          key={code}
          type="button"
          className={styles.langButton}
          aria-pressed={code === lang}
          onClick={() => setLang(code)}
        >
          {t(`lang.${code}`)}
        </button>
      ))}
    </div>
  );
}

const ROLE_KEYS: Record<Role, MessageKey> = {
  admin: "users.roleAdmin",
  editor: "users.roleEditor",
  viewer: "users.roleViewer",
  portal: "users.rolePortal",
};

const RIGHTS_KEYS: Record<Role, MessageKey> = {
  admin: "nav.rightsAdmin",
  editor: "nav.rightsEditor",
  viewer: "nav.rightsViewer",
  portal: "nav.rightsPortal",
};

type Ring = "on" | "off" | "neutral";

/** Own account summary; loads on mount, on opening and on account changes. */
function useAccountInfo(open: boolean): AccountInfo | null {
  const [info, setInfo] = useState<AccountInfo | null>(null);
  const current = useRef<AbortController | null>(null);

  const load = useCallback(() => {
    // Nur die juengste Anfrage zaehlt.
    current.current?.abort();
    const controller = new AbortController();
    current.current = controller;
    api
      .account(controller.signal)
      .then((next) => {
        if (current.current === controller) setInfo(next);
      })
      .catch(() => {
        /* keep the last state */
      });
  }, []);

  useEffect(() => {
    load();
    window.addEventListener(ACCOUNT_CHANGED, load);
    return () => {
      window.removeEventListener(ACCOUNT_CHANGED, load);
      current.current?.abort();
    };
  }, [load]);

  useEffect(() => {
    if (open) load();
  }, [open, load]);

  return info;
}

/** Initial disc with security ring. */
function AccountAvatar({ initial, ring, large }: { initial: string; ring: Ring; large?: boolean }) {
  return (
    <span className={large ? styles.avatarLg : styles.avatarDisc} data-ring={ring} aria-hidden="true">
      <svg className={styles.avatarRing} viewBox="0 0 36 36">
        <circle cx="18" cy="18" r="17" />
      </svg>
      <span className={styles.avatarInitial}>{initial}</span>
      {ring === "off" && <span className={styles.avatarDot} />}
    </span>
  );
}

function AccountMenu() {
  const { t } = useI18n();
  const { username, role, logout } = useAuth();
  const { open, setOpen, ref } = usePopup();
  const info = useAccountInfo(open);
  const panelId = useId();

  const name = username ?? t("nav.account");
  const initial = (username ?? "?").trim().charAt(0).toUpperCase() || "?";
  const ownRole = info?.role ?? role;
  const roleText = ownRole ? t(ROLE_KEYS[ownRole]) : "";
  const canMfa = ownRole !== null && ownRole !== "portal";
  // Neutral until known, and for accounts without MFA.
  const ring: Ring = !info || !canMfa ? "neutral" : info.mfaEnabled ? "on" : "off";
  const close = () => setOpen(false);

  // Disclosure, not role=menu: holds links, a language group and a button.
  return (
    <div
      className={styles.menu}
      ref={ref}
      onBlur={(event) => {
        // Tab past the panel closes it.
        const next = event.relatedTarget as Node | null;
        if (open && next && !event.currentTarget.contains(next)) setOpen(false);
      }}
    >
      <button
        type="button"
        className={styles.who}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={
          roleText ? t("nav.accountMenuAs", { name, role: roleText }) : t("nav.accountMenu")
        }
        onClick={() => setOpen((value) => !value)}
      >
        <AccountAvatar initial={initial} ring={ring} />
        <span className={styles.whoText} aria-hidden="true">
          <span className={styles.whoName}>{name}</span>
          {roleText && <span className={styles.whoRole}>{roleText}</span>}
        </span>
        <svg className={styles.whoChev} viewBox="0 0 24 24" aria-hidden="true">
          <path d="M6 9l6 6 6-6" />
        </svg>
      </button>
      {open ? (
        <div className={styles.menuList} id={panelId}>
          <div className={styles.menuHead}>
            <AccountAvatar initial={initial} ring={ring} large />
            <div className={styles.menuHeadText}>
              <div className={styles.menuHeadName}>{name}</div>
              {ownRole && (
                <div className={styles.menuHeadMeta}>
                  {roleText}, {t(RIGHTS_KEYS[ownRole])}
                </div>
              )}
            </div>
          </div>
          <Link to="/konto" className={styles.menuItem} onClick={close}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <circle cx="12" cy="8.5" r="3.5" />
              <path d="M5 20c.8-3.6 3.6-5.5 7-5.5s6.2 1.9 7 5.5" />
            </svg>
            <span className={styles.menuGrow}>{t("nav.myAccount")}</span>
          </Link>
          <Link to="/konto#konto-sicherheit" className={styles.menuItem} onClick={close}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M12 3l7 3v5.5c0 4.4-3 8-7 9.5-4-1.5-7-5.1-7-9.5V6l7-3z" />
              <path d="M9 12l2 2 4-4" />
            </svg>
            <span className={styles.menuGrow}>{t("nav.passwordMfa")}</span>
            {info && canMfa ? (
              info.mfaEnabled ? (
                <span className={styles.menuTagOk}>{t("account.mfaOn")}</span>
              ) : (
                <span className={styles.menuTagWarn}>{t("account.setUpMfa")}</span>
              )
            ) : null}
          </Link>
          {canMfa && (
            <Link
              to="/konto#konto-tokens"
              className={styles.menuItem}
              onClick={close}
              aria-label={
                info?.tokenCount !== undefined
                  ? t("nav.tokenCount", { count: info.tokenCount })
                  : undefined
              }
            >
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <circle cx="8" cy="15" r="4" />
                <path d="M11 12l8-8M16 7l2 2M14 9l2 2" />
              </svg>
              <span className={styles.menuGrow}>{t("tokens.title")}</span>
              {info?.tokenCount !== undefined && (
                <span className={styles.menuCount} aria-hidden="true">
                  {info.tokenCount}
                </span>
              )}
            </Link>
          )}
          <div className={styles.menuRow}>
            <span>{t("theme.title")}</span>
            <ThemePicker />
          </div>
          <div className={styles.menuRow}>
            <span>{t("lang.label")}</span>
            <LangSwitch />
          </div>
          <div className={styles.menuSep} role="presentation" />
          <button type="button" className={styles.menuItemOut} onClick={() => logout()}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M14 4h4a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-4" />
              <path d="M10 16l-4-4 4-4M6 12h10" />
            </svg>
            <span className={styles.menuGrow}>{t("account.logout")}</span>
          </button>
        </div>
      ) : null}
    </div>
  );
}

function ThemeButton() {
  const { t } = useI18n();
  const { dark, toggle } = useTheme();
  const label = dark ? t("nav.themeToLight") : t("nav.themeToDark");
  return (
    <button type="button" className={styles.iconButton} aria-label={label} title={label} onClick={toggle}>
      {dark ? (
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="12" r="4" />
          <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
        </svg>
      ) : (
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" />
        </svg>
      )}
    </button>
  );
}

/** Full-screen list of every area and page, for the phone's "More" tab. */
function AreasSheet({
  areas,
  onClose,
  onSearch,
}: {
  areas: Area[];
  onClose: () => void;
  onSearch: () => void;
}) {
  const { t } = useI18n();
  const { logout, username } = useAuth();
  const { dark, toggle } = useTheme();
  const location = useLocation();
  const first = useRef(location.pathname);
  const sheetRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (location.pathname !== first.current) onClose();
  }, [location.pathname, onClose]);

  useEffect(() => {
    const restoreTo = document.activeElement as HTMLElement | null;
    focusFirst(sheetRef.current);
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") onClose();
      else if (sheetRef.current && trapTab(sheetRef.current, event)) event.preventDefault();
    }
    document.addEventListener("keydown", onKey);
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
      restoreTo?.focus();
    };
  }, [onClose]);

  return (
    <div ref={sheetRef} className={styles.sheet} role="dialog" aria-modal="true" aria-label={t("nav.allAreas")}>
      <div className={styles.sheetHead}>
        <h2 className={styles.sheetTitle}>{t("nav.allAreas")}</h2>
        <button type="button" className={styles.iconButton} aria-label={t("nav.close")} onClick={onClose}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M6 6l12 12M18 6L6 18" />
          </svg>
        </button>
      </div>
      <button type="button" className={styles.sheetSearch} onClick={onSearch}>
        {ICONS.guide}
        <span>{t("nav.search")}</span>
      </button>
      <div className={styles.sheetGroups}>
        {areas.map((area) => (
          <section key={area.key} className={styles.sheetGroup}>
            <h3 className={styles.sheetGroupTitle}>{t(area.labelKey)}</h3>
            {area.pages.map((page) => (
              <NavLink
                key={page.to}
                to={page.to}
                end={page.end}
                className={({ isActive }) => (isActive ? styles.sheetLinkActive : styles.sheetLink)}
              >
                <span className={styles.sheetIcon}>{ICONS[page.icon]}</span>
                <span>{t(page.labelKey)}</span>
                <Badge count={page.badge} />
              </NavLink>
            ))}
          </section>
        ))}
        <section className={styles.sheetGroup}>
          <h3 className={styles.sheetGroupTitle}>{username ?? t("nav.account")}</h3>
          <NavLink to="/konto" className={styles.sheetLink}>
            <span className={styles.sheetIcon}>{ICONS.users}</span>
            <span>{t("nav.account")}</span>
          </NavLink>
          <button type="button" className={styles.sheetLink} onClick={toggle}>
            <span className={styles.sheetIcon}>{ICONS.settings}</span>
            <span>{dark ? t("nav.themeToLight") : t("nav.themeToDark")}</span>
          </button>
          <div className={styles.sheetRow}>
            <span>{t("theme.title")}</span>
            <ThemePicker />
          </div>
          <div className={styles.sheetRow}>
            <span>{t("lang.label")}</span>
            <LangSwitch />
          </div>
          <button type="button" className={styles.sheetLink} onClick={() => logout()}>
            <span className={styles.sheetIcon}>{ICONS.release}</span>
            <span>{t("account.logout")}</span>
          </button>
        </section>
      </div>
    </div>
  );
}

const TABS: { to: string; icon: string; labelKey: MessageKey; area: string; end?: boolean }[] = [
  { to: "/", icon: "overview", labelKey: "nav.overview", area: "overview", end: true },
  { to: "/protokoll", icon: "log", labelKey: "nav.log", area: "log" },
  { to: "/listen/url", icon: "lists", labelKey: "nav.lists", area: "lists" },
];

export function Shell({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const { canEdit, isAdmin, isPrimary, primaryUrl } = useAuth();
  const { settings } = useSettings();
  const location = useLocation();
  const path = location.pathname;

  const [guideOpen, setGuideOpen] = useState(false);
  const [sheetOpen, setSheetOpen] = useState(false);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setGuideOpen((value) => !value);
      }
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const areas = useAreas();
  const active = areaOf(areas, path);

  // Read-only notice: content pages need edit rights, settings need admin.
  const needsEdit =
    path.startsWith("/geraete") ||
    path.startsWith("/listen") ||
    path.startsWith("/zeitplaene") ||
    path.startsWith("/rewrites") ||
    path.startsWith("/conditional-forwarding");
  const needsAdmin =
    path.startsWith("/einstellungen") ||
    path.startsWith("/module") ||
    path.startsWith("/zertifikate") ||
    path.startsWith("/justhome") ||
    path.startsWith("/justport") ||
    path.startsWith("/justzone") ||
    path.startsWith("/justacme") ||
    path.startsWith("/justdhcp") ||
    path.startsWith("/justspeed");
  // Followers are read-only everywhere except the HA page.
  const follower = !isPrimary && !path.startsWith("/ha");
  const readOnly = follower || (needsEdit && !canEdit) || (needsAdmin && !isAdmin);

  const instance = settings.instanceName.trim();
  const showInstance = instance !== "" && instance !== "JustDNS";
  useEffect(() => {
    document.title = showInstance ? `${instance} · JustDNS` : "JustDNS";
  }, [instance, showInstance]);

  const sheetCount = areas
    .filter((area) => !TABS.some((tab) => tab.area === area.key))
    .reduce((sum, area) => sum + area.pages.reduce((n, page) => n + (page.badge ?? 0), 0), 0);
  const moreActive = !TABS.some((tab) => tab.area === active?.key);

  return (
    <div className={styles.shell}>
      <a className={styles.skip} href="#main">
        {t("nav.skip")}
      </a>

      <header className={styles.bar}>
        <NavLink to="/" className={styles.brand} aria-label="JustDNS">
          <svg className={styles.mark} viewBox="0 0 32 32" aria-hidden="true">
            <circle className={styles.markRing} cx="16" cy="16" r="12" />
            <circle className={styles.markCore} cx="16" cy="16" r="5.5" />
          </svg>
          <span className={styles.wordmark}>JustDNS</span>
          {showInstance && <span className={styles.instance}>{instance}</span>}
        </NavLink>

        <Capsules areas={areas} active={active} />

        <div className={styles.barRight}>
          <button
            type="button"
            className={styles.allButton}
            onClick={() => setGuideOpen(true)}
            aria-label={t("nav.allAreas")}
          >
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <rect x="4" y="4" width="6.5" height="6.5" rx="1.6" />
              <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.6" />
              <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.6" />
              <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.6" />
            </svg>
            <span className={styles.allLabel}>{t("nav.allAreas")}</span>
            <kbd className={styles.allKbd}>{t("nav.shortcutMod")} K</kbd>
          </button>
          <ThemeButton />
          <AccountMenu />
        </div>
      </header>

      <SectionTabs area={active} />

      {(follower || readOnly) && (
        <div className={styles.notice} role="status">
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <rect x="4" y="11" width="16" height="9" rx="2" />
            <path d="M8 11V7a4 4 0 0 1 8 0v4" />
          </svg>
          <span>
            {follower ? t("common.followerReadOnly") : t("common.readOnly")}
            {follower && primaryUrl && (
              <>
                {" "}
                <a href={primaryUrl}>{primaryUrl}</a>
              </>
            )}
          </span>
        </div>
      )}

      <RestartBanner />
      <UpdateBanner />
      <InstallBanner />

      <FeatureGuide open={guideOpen} onClose={() => setGuideOpen(false)} />
      {sheetOpen && (
        <AreasSheet
          areas={areas}
          onClose={() => setSheetOpen(false)}
          onSearch={() => {
            setSheetOpen(false);
            setGuideOpen(true);
          }}
        />
      )}

      <main id="main" className={styles.main} key={active?.key}>
        {children}
        <footer className={styles.footer}>
          <span>
            JustDNS <span className={styles.version}>{__APP_VERSION__}</span>
          </span>
          <DiscordLink />
        </footer>
      </main>

      <nav className={styles.tabbar} aria-label={t("nav.primary")}>
        {TABS.map((tab) => {
          const current = active?.key === tab.area;
          return (
            <NavLink
              key={tab.to}
              to={tab.to}
              end={tab.end}
              className={styles.tab}
              data-current={current || undefined}
              aria-current={current ? "page" : undefined}
            >
              <span className={styles.tabIcon}>{ICONS[tab.icon]}</span>
              <span className={styles.tabLabel}>{t(tab.labelKey)}</span>
            </NavLink>
          );
        })}
        <button
          type="button"
          className={styles.tab}
          data-current={moreActive || undefined}
          aria-expanded={sheetOpen}
          aria-haspopup="dialog"
          onClick={() => setSheetOpen(true)}
        >
          <span className={styles.tabIcon}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <rect x="4" y="4" width="6.5" height="6.5" rx="1.6" />
              <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.6" />
              <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.6" />
              <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.6" />
            </svg>
          </span>
          <span className={styles.tabLabel}>{t("nav.more")}</span>
          <Badge count={sheetCount} />
        </button>
      </nav>
    </div>
  );
}
