import { NavLink, useLocation } from "react-router-dom";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { useAuth } from "../state/auth";
import { api } from "../lib/api";
import { useJustHomeAvailable } from "../lib/home";
import { ICONS } from "../lib/icons";
import { LANGS, useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { focusFirst, trapTab } from "../lib/focus";
import { useTheme } from "../lib/theme";
import { useSettings } from "../state/settings";
import { FeatureGuide } from "./FeatureGuide";
import { InstallBanner } from "./InstallBanner";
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
function useAreas(accessPending: number): Area[] {
  const { isAdmin, demo } = useAuth();
  const { settings } = useSettings();
  const cfOn = settings.modules?.conditionalForwarding?.enabled ?? false;
  const homeOn =
    useJustHomeAvailable() === true && (settings.modules?.justHome?.enabled ?? false);

  const admin = <T,>(item: T): T[] => (isAdmin ? [item] : []);

  return [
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
        ...(homeOn ? [{ to: "/justhome", icon: "justhome", labelKey: "nav.justhome" as MessageKey }] : []),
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
        ...(isAdmin || demo
          ? [{ to: "/ha", icon: "ha", labelKey: "nav.ha" as MessageKey }]
          : []),
        ...admin<Page>({ to: "/zertifikate", icon: "certs", labelKey: "nav.certs" }),
        ...admin<Page>({ to: "/freigaben", icon: "release", labelKey: "nav.access", badge: accessPending }),
        ...admin<Page>({ to: "/benutzer", icon: "users", labelKey: "nav.users" }),
        ...admin<Page>({ to: "/berichte", icon: "reports", labelKey: "nav.reports" }),
        ...admin<Page>({ to: "/system", icon: "system", labelKey: "nav.systemLogs" }),
        ...admin<Page>({ to: "/audit", icon: "audit", labelKey: "nav.audit" }),
      ],
      extra: ["/konto"],
    },
  ];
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
      if (event.key === "Escape") setOpen(false);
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

function AccountMenu() {
  const { t } = useI18n();
  const { username, logout } = useAuth();
  const { open, setOpen, ref } = usePopup();
  const initial = (username ?? "?").trim().charAt(0).toUpperCase() || "?";

  return (
    <div className={styles.menu} ref={ref}>
      <button
        type="button"
        className={styles.avatar}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={t("nav.accountMenu")}
        title={username ?? t("nav.account")}
        onClick={() => setOpen((value) => !value)}
      >
        {initial}
      </button>
      {open ? (
        <div className={styles.menuList} role="menu">
          <div className={styles.menuHead}>{username ?? t("nav.account")}</div>
          <NavLink to="/konto" role="menuitem" className={styles.menuItem}>
            {t("nav.account")}
          </NavLink>
          <div className={styles.menuRow}>
            <span>{t("lang.label")}</span>
            <LangSwitch />
          </div>
          <button type="button" role="menuitem" className={styles.menuItem} onClick={() => logout()}>
            {t("account.logout")}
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
  demo = false,
}: {
  areas: Area[];
  onClose: () => void;
  onSearch: () => void;
  /** The public demo node has no account, so the account block is withheld. */
  demo?: boolean;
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
          <h3 className={styles.sheetGroupTitle}>{demo ? t("lang.label") : username ?? t("nav.account")}</h3>
          {!demo && (
            <NavLink to="/konto" className={styles.sheetLink}>
              <span className={styles.sheetIcon}>{ICONS.users}</span>
              <span>{t("nav.account")}</span>
            </NavLink>
          )}
          <button type="button" className={styles.sheetLink} onClick={toggle}>
            <span className={styles.sheetIcon}>{ICONS.settings}</span>
            <span>{dark ? t("nav.themeToLight") : t("nav.themeToDark")}</span>
          </button>
          <div className={styles.sheetRow}>
            <span>{t("lang.label")}</span>
            <LangSwitch />
          </div>
          {!demo && (
            <button type="button" className={styles.sheetLink} onClick={() => logout()}>
              <span className={styles.sheetIcon}>{ICONS.release}</span>
              <span>{t("account.logout")}</span>
            </button>
          )}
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
  const { canEdit, isAdmin, isPrimary, primaryUrl, demo } = useAuth();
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

  // Pending access requests, badge on Freigaben. Re-read on navigation.
  const [accessPending, setAccessPending] = useState(0);
  useEffect(() => {
    if (!isAdmin) {
      setAccessPending(0);
      return;
    }
    const controller = new AbortController();
    const refresh = () => {
      api
        .accessRequests(controller.signal)
        .then((requests) => setAccessPending(requests.length))
        .catch(() => {
          /* keep the last count */
        });
    };
    refresh();
    const timer = window.setInterval(refresh, 20000);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [isAdmin, path]);

  const areas = useAreas(accessPending);
  const active = areaOf(areas, path);

  // Read-only notice: content pages need edit rights, settings need admin.
  const needsEdit =
    path.startsWith("/geraete") ||
    path.startsWith("/listen") ||
    path.startsWith("/zeitplaene") ||
    path.startsWith("/rewrites") ||
    path.startsWith("/conditional-forwarding");
  const needsAdmin =
    path.startsWith("/einstellungen") || path.startsWith("/zertifikate") || path.startsWith("/justhome");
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

      {demo && (
        <div className={styles.demoBanner} role="status">
          <svg
            className={styles.demoBannerIcon}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M12 3l9 16H3L12 3z" />
            <path d="M12 10v4M12 17v.01" />
          </svg>
          <span>{t("demo.banner")}</span>
        </div>
      )}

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
          {!demo && <AccountMenu />}
        </div>
      </header>

      <SectionTabs area={active} />

      {!demo && (follower || readOnly) && (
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

      <UpdateBanner />
      <InstallBanner />

      <FeatureGuide open={guideOpen} onClose={() => setGuideOpen(false)} />
      {sheetOpen && (
        <AreasSheet
          areas={areas}
          demo={demo}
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
          JustDNS <span className={styles.version}>{__APP_VERSION__}</span>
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
