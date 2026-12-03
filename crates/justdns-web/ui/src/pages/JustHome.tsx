import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, Navigate, NavLink, useNavigate } from "react-router-dom";

import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import {
  api,
  apiErrorText,
  type HomeAccess,
  type HomeEntry,
  type HomePortal,
  type HomeStatusView,
  type HomeSuggestion,
  type HomeView,
} from "../lib/api";
import {
  defaultIcon,
  entryCount,
  HOME_LIMITS,
  hostOf,
  hostProblem,
  loadBrands,
  localId,
  matchBrand,
  noteHomeAvailable,
  normalizeHost,
  portalUrl,
  suggestedIpv4,
  useHomeStatus,
  useJustHomeAvailable,
} from "../lib/home";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import { UI } from "./HomeIcon";
import styles from "./JustHome.module.css";

const IPV4 = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;

/** Entries built from detected services, with a brand logo when one matches. */
export async function entriesFromSuggestions(items: HomeSuggestion[]): Promise<HomeEntry[]> {
  const brands = await loadBrands().catch(() => []);
  return items.map((item) => {
    const brand = matchBrand(brands, item.name, item.url);
    return {
      id: localId(),
      title: item.name.slice(0, HOME_LIMITS.title),
      url: item.url,
      description: "",
      icon: brand
        ? { kind: "brand", name: brand.slug, value: brand.path, color: "green" }
        : defaultIcon(item.name),
      check: true,
    };
  });
}

export function JustHome() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const { isAdmin, isPrimary } = useAuth();
  const canWrite = isAdmin && isPrimary;
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.justHome?.enabled ?? false;
  const known = useJustHomeAvailable();
  const status = useHomeStatus();

  const [view, setView] = useState<HomeView | null>(null);
  const [suggestions, setSuggestions] = useState<HomeSuggestion[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);

  const load = useCallback(
    (signal?: AbortSignal) =>
      api
        .home(signal)
        .then((next) => {
          noteHomeAvailable(next.available);
          setView(next);
          setError(null);
        })
        .catch(() => {
          if (!signal?.aborted) setError(t("home.loadFailed"));
        }),
    [t],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    api
      .homeSuggestions(controller.signal)
      .then(setSuggestions)
      .catch(() => {
        // Optional extra.
      });
    return () => controller.abort();
  }, [load]);

  if (known === false || view?.available === false) return <Navigate to="/" replace />;

  const portals = view?.portals ?? [];
  const canCreate = canWrite && moduleOn && portals.length < HOME_LIMITS.portals;

  return (
    <div className={styles.page}>
      <div className={styles.header}>
        <div>
          <h1 className={styles.title}>
            {t("home.title")}
            <span className={styles.betaTag}>{t("home.beta")}</span>
            <InfoHint label={t("home.title")} text={t("home.hint")} />
          </h1>
          <p className={styles.lead}>{t("home.lead")}</p>
        </div>
        {canCreate ? (
          <button type="button" className={styles.primaryButton} onClick={() => setCreating(true)}>
            {UI.plus}
            {t("home.newPortal")}
          </button>
        ) : null}
      </div>

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("home.moduleOff")}</p>
          <NavLink to="/einstellungen" className={styles.noticeLink}>
            {t("home.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {!isAdmin ? <p className={styles.muted}>{t("home.adminOnly")}</p> : null}

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {view ? (
        <ServerPanel view={view} canWrite={canWrite} moduleOn={moduleOn} onSaved={setView} />
      ) : null}

      {view === null ? (
        !error ? <p className={styles.muted}>{t("common.loading")}</p> : null
      ) : (
        <div className={styles.cardGrid}>
          {portals.map((portal) => (
            <PortalCard
              key={portal.id}
              portal={portal}
              status={status}
              conflict={view.hostConflicts.includes(portal.host)}
              canWrite={canWrite}
            />
          ))}
          {canCreate ? (
            <button type="button" className={styles.newCard} onClick={() => setCreating(true)}>
              <span className={styles.newCardPlus}>{UI.plus}</span>
              <span className={styles.newCardTitle}>{t("home.newPortalCard")}</span>
              <span className={styles.muted}>{t("home.newPortalCardSub")}</span>
            </button>
          ) : null}
          {portals.length === 0 && !canCreate ? (
            <div className={styles.empty}>
              <p className={styles.emptyTitle}>{t("home.emptyTitle")}</p>
              <p className={styles.muted}>{t("home.emptyBody")}</p>
            </div>
          ) : null}
        </div>
      )}

      {suggestions.length > 0 ? (
        <section className={styles.detected}>
          <span className={styles.detectedIcon}>{UI.search}</span>
          <div className={styles.detectedText}>
            <strong>
              {suggestions.length === 1
                ? t("home.detectedOne")
                : t("home.detected", { n: suggestions.length })}
            </strong>
            <span className={styles.muted}>{t("home.detectedSub")}</span>
          </div>
          <div className={styles.detectedChips}>
            {suggestions.slice(0, 3).map((item) => (
              <span key={item.url} className={styles.tag}>
                {hostOf(item.url)}
              </span>
            ))}
            {suggestions.length > 3 ? (
              <span className={styles.tag}>+{suggestions.length - 3}</span>
            ) : null}
          </div>
        </section>
      ) : null}

      {creating && view ? (
        <CreatePortalDialog
          portals={portals}
          suggestions={suggestions}
          onClose={() => setCreating(false)}
          onCreated={(portal) => {
            setCreating(false);
            navigate(`/justhome/${encodeURIComponent(portal.id)}`);
          }}
        />
      ) : null}
    </div>
  );
}

/** Where portal names resolve to, and whether the portal web server runs. */
function ServerPanel({
  view,
  canWrite,
  moduleOn,
  onSaved,
}: {
  view: HomeView;
  canWrite: boolean;
  moduleOn: boolean;
  onSaved: (view: HomeView) => void;
}) {
  const { t } = useI18n();
  const empty = view.serverIpv4.trim() === "";
  const [editing, setEditing] = useState(false);
  const [v4, setV4] = useState(view.serverIpv4 || suggestedIpv4());
  const [v6, setV6] = useState(view.serverIpv6);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setV4(view.serverIpv4 || suggestedIpv4());
    setV6(view.serverIpv6);
  }, [view.serverIpv4, view.serverIpv6]);

  const v4Bad = v4.trim() !== "" && !IPV4.test(v4.trim());
  const v6Bad = v6.trim() !== "" && !v6.includes(":");

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!v4.trim() || v4Bad || v6Bad) {
      setError(t("home.server.invalid"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      onSaved(await api.setHomeServer(v4.trim(), v6.trim()));
      setEditing(false);
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  const form =
    canWrite && (empty || editing) ? (
      <form className={styles.serverForm} onSubmit={save}>
        <label className={styles.formField}>
          <span className={styles.fieldLabel}>IPv4</span>
          <input
            className={styles.input}
            value={v4}
            data-invalid={v4Bad || undefined}
            placeholder="192.168.1.2"
            inputMode="decimal"
            onChange={(e) => setV4(e.target.value)}
          />
        </label>
        <label className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.server.ipv6")}</span>
          <input
            className={styles.input}
            value={v6}
            data-invalid={v6Bad || undefined}
            placeholder="fd00::2"
            onChange={(e) => setV6(e.target.value)}
          />
        </label>
        <div className={styles.serverActions}>
          <button type="submit" className={styles.primaryButton} disabled={busy}>
            {t("home.server.save")}
          </button>
          {editing ? (
            <button type="button" className={styles.ghostButton} onClick={() => setEditing(false)}>
              {t("home.cancel")}
            </button>
          ) : null}
        </div>
        {error ? <p className={styles.fieldError}>{error}</p> : null}
      </form>
    ) : null;

  return (
    <>
      {empty ? (
        <div className={styles.notice} data-tone="warn" role="status">
          <div className={styles.noticeBody}>
            <strong>{t("home.server.emptyTitle")}</strong>
            <p>{t("home.server.emptyBody")}</p>
            {v4 && canWrite && !view.serverIpv4 ? (
              <p className={styles.muted}>{t("home.server.suggested", { ip: v4 })}</p>
            ) : null}
            {form}
          </div>
        </div>
      ) : (
        <div className={styles.serverStrip}>
          <span className={styles.muted}>{t("home.server.pointsTo")}</span>
          <span className={styles.mono}>{view.serverIpv4}</span>
          {view.serverIpv6 ? <span className={styles.mono}>{view.serverIpv6}</span> : null}
          {canWrite && !editing ? (
            <button type="button" className={styles.linkButton} onClick={() => setEditing(true)}>
              {t("home.server.change")}
            </button>
          ) : null}
          {editing ? form : null}
        </div>
      )}
      {moduleOn && !view.listening ? (
        <div className={styles.notice} data-tone="warn" role="status">
          <div className={styles.noticeBody}>
            <strong>{t("home.server.notListeningTitle")}</strong>
            <p>{t("home.server.notListeningBody")}</p>
          </div>
        </div>
      ) : null}
    </>
  );
}

function visibleFor(portal: HomePortal, t: ReturnType<typeof useI18n>["t"]): string {
  if (portal.access === "public") return t("home.visible.public");
  if (portal.users.length === 0) return t("home.visible.allUsers");
  return t("home.visible.users", { names: portal.users.join(", ") });
}

function StatusSummary({
  portal,
  status,
}: {
  portal: HomePortal;
  status: HomeStatusView["entries"];
}) {
  const { t } = useI18n();
  const checked = portal.sections.flatMap((section) =>
    section.entries.filter((entry) => entry.check),
  );
  if (checked.length === 0) {
    return (
      <span className={styles.statusLine}>
        <span className={styles.dot} data-state="none" />
        {t("home.status.none")}
      </span>
    );
  }
  const down = checked.filter((entry) => status[entry.id]?.state === "down").length;
  const up = checked.filter((entry) => status[entry.id]?.state === "up").length;
  const state = down > 0 ? "down" : up === checked.length ? "up" : "unknown";
  const text =
    down > 0
      ? down === 1
        ? t("home.status.downOne")
        : t("home.status.down", { n: down })
      : up === checked.length
        ? t("home.status.allUp")
        : t("home.status.pending");
  return (
    <span className={styles.statusLine}>
      <span className={styles.dot} data-state={state} />
      {text}
    </span>
  );
}

function PortalCard({
  portal,
  status,
  conflict,
  canWrite,
}: {
  portal: HomePortal;
  status: HomeStatusView["entries"];
  conflict: boolean;
  canWrite: boolean;
}) {
  const { t } = useI18n();
  const entries = entryCount(portal);
  const initials = portal.users.slice(0, 4);
  return (
    <article className={styles.card}>
      <div className={styles.cardHead}>
        <span className={styles.portalMark} data-access={portal.access}>
          {UI.layout}
        </span>
        <div className={styles.cardIdent}>
          <h2 className={styles.cardName}>{portal.name}</h2>
          <a
            className={styles.hostLink}
            href={portalUrl(portal.host)}
            target="_blank"
            rel="noreferrer noopener"
            title={t("home.openPortal")}
          >
            <span className={styles.hostText}>{portal.host}</span>
            {UI.external}
          </a>
        </div>
        <Link to={`/justhome/${encodeURIComponent(portal.id)}`} className={styles.ghostButton}>
          {UI.edit}
          {canWrite ? t("home.edit") : t("home.view")}
        </Link>
      </div>
      <div className={styles.tagLine}>
        {portal.access === "public" ? (
          <span className={styles.tag} data-tone="ok">
            {UI.globe}
            {t("home.access.public")}
          </span>
        ) : (
          <span className={styles.tag} data-tone="info">
            {UI.lock}
            {t("home.access.login")}
          </span>
        )}
        <span className={styles.tag}>
          {entries === 1 ? t("home.entriesOne") : t("home.entries", { n: entries })}
        </span>
      </div>
      {conflict ? (
        <p className={styles.conflict} role="status">
          {UI.warn}
          <span>{t("home.conflict")}</span>
        </p>
      ) : null}
      <div className={styles.cardFoot}>
        <div className={styles.footRow}>
          <span className={styles.muted}>{t("home.visibleFor")}</span>
          <strong className={styles.footValue}>{visibleFor(portal, t)}</strong>
        </div>
        <div className={styles.footRow}>
          {portal.access === "login" && initials.length > 0 ? (
            <span className={styles.avatars} aria-hidden="true">
              {initials.map((name) => (
                <span key={name} className={styles.avatar}>
                  {Array.from(name)[0]?.toUpperCase()}
                </span>
              ))}
            </span>
          ) : (
            <span className={styles.muted}>
              {portal.access === "public" ? t("home.noLogin") : t("home.withLogin")}
            </span>
          )}
          <StatusSummary portal={portal} status={status} />
        </div>
      </div>
    </article>
  );
}

function CreatePortalDialog({
  portals,
  suggestions,
  onClose,
  onCreated,
}: {
  portals: HomePortal[];
  suggestions: HomeSuggestion[];
  onClose: () => void;
  onCreated: (portal: HomePortal) => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState("");
  const [host, setHost] = useState("");
  const [access, setAccess] = useState<HomeAccess>("public");
  const [prefill, setPrefill] = useState(false);
  const [touched, setTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const cleanHost = normalizeHost(host);
  const hostIssue = hostProblem(cleanHost, portals);
  const nameIssue = !name.trim()
    ? "home.err.nameEmpty"
    : Array.from(name.trim()).length > HOME_LIMITS.title
      ? "home.err.titleLong"
      : null;

  async function submit(event: FormEvent) {
    event.preventDefault();
    setTouched(true);
    if (hostIssue || nameIssue) return;
    setBusy(true);
    setError(null);
    try {
      const entries = prefill
        ? await entriesFromSuggestions(suggestions.slice(0, HOME_LIMITS.entries))
        : [];
      const created = await api.createHomePortal({
        name: name.trim(),
        host: cleanHost,
        access,
        users: [],
        sections: [
          {
            id: "",
            title: t("home.defaultSection"),
            entries: entries.map((entry) => ({ ...entry, id: "" })),
          },
        ],
      });
      onCreated(created);
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
      setBusy(false);
    }
  }

  return (
    <Modal open onClose={onClose} title={t("home.create.title")}>
      <form className={styles.dialogForm} onSubmit={submit}>
        <label className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.portal.name")}</span>
          <input
            className={styles.input}
            value={name}
            maxLength={HOME_LIMITS.title}
            placeholder={t("home.portal.namePlaceholder")}
            data-invalid={(touched && nameIssue) || undefined}
            onChange={(e) => setName(e.target.value)}
          />
          {touched && nameIssue ? <span className={styles.fieldError}>{t(nameIssue)}</span> : null}
        </label>
        <label className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.portal.host")}</span>
          <input
            className={`${styles.input} ${styles.monoInput}`}
            value={host}
            placeholder="home.lan"
            autoCapitalize="off"
            spellCheck={false}
            data-invalid={(touched && hostIssue) || undefined}
            onChange={(e) => setHost(e.target.value)}
          />
          {touched && hostIssue ? (
            <span className={styles.fieldError}>{t(hostIssue)}</span>
          ) : (
            <span className={styles.fieldHint}>{t("home.portal.hostHint")}</span>
          )}
        </label>
        <div className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.portal.access")}</span>
          <AccessSwitch value={access} onChange={setAccess} />
          <span className={styles.fieldHint}>
            {access === "public" ? t("home.access.publicHint") : t("home.access.loginHint")}
          </span>
        </div>
        {suggestions.length > 0 ? (
          <label className={styles.checkLine}>
            <input
              type="checkbox"
              checked={prefill}
              onChange={(e) => setPrefill(e.target.checked)}
            />
            {t("home.create.prefill", { n: suggestions.length })}
          </label>
        ) : null}
        {error ? (
          <p className={styles.banner} role="alert">
            {error}
          </p>
        ) : null}
        <div className={styles.dialogActions}>
          <button type="button" className={styles.ghostButton} onClick={onClose}>
            {t("home.cancel")}
          </button>
          <button type="submit" className={styles.primaryButton} disabled={busy}>
            {t("home.create.submit")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function AccessSwitch({
  value,
  onChange,
  disabled,
}: {
  value: HomeAccess;
  onChange: (next: HomeAccess) => void;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.segmented} role="group" aria-label={t("home.portal.access")}>
      {(["public", "login"] as const).map((option) => (
        <button
          key={option}
          type="button"
          data-on={value === option || undefined}
          aria-pressed={value === option}
          disabled={disabled}
          onClick={() => onChange(option)}
        >
          {option === "public" ? t("home.access.public") : t("home.access.login")}
        </button>
      ))}
    </div>
  );
}
