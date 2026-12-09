import { useCallback, useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Link, Navigate, NavLink } from "react-router-dom";

import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import {
  api,
  apiErrorText,
  type HomeAccess,
  type HomeColor,
  type HomeEntry,
  type HomePortal,
  type HomeStatusView,
  type HomeSuggestion,
  type HomeSymbol,
  type HomeView,
  type Role,
  type UserInfo,
} from "../lib/api";
import {
  copyText,
  designerUrl,
  entryCount,
  HOME_LIMITS,
  hostOf,
  localId,
  noteHomeAvailable,
  portalUrl,
  predictHost,
  smartIcon,
  useHomeStatus,
  useHomeSymbols,
  useJustHomeAvailable,
  useUserList,
} from "../lib/home";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import { UI } from "./HomeIcon";
import styles from "./JustHome.module.css";

const TILE_COLORS: HomeColor[] = ["green", "blue", "violet", "amber", "rose"];

/** Stable colour per name, so a prefilled portal is not all one colour. */
export function colorFor(text: string): HomeColor {
  let hash = 0;
  for (const char of text.toLowerCase()) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return TILE_COLORS[hash % TILE_COLORS.length];
}

/** Entries built from detected services, with the best matching icon. */
export async function entriesFromSuggestions(
  items: HomeSuggestion[],
  symbols: HomeSymbol[],
): Promise<HomeEntry[]> {
  return Promise.all(
    items.map(async (item) => ({
      id: localId(),
      title: item.name.slice(0, HOME_LIMITS.title),
      url: item.url,
      description: "",
      icon: await smartIcon(item.name, item.url, symbols, colorFor(item.name)),
      check: true,
    })),
  );
}

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

export function JustHome() {
  const { t } = useI18n();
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
  const firstRun = view !== null && portals.length === 0;

  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h1 className={styles.title}>
            {t("home.title")}
            <InfoHint label={t("home.title")} text={t("home.hint")} />
          </h1>
          <p className={styles.lead}>
            {portals.length > 0
              ? rich(t(portals.length === 1 ? "home.sentenceOne" : "home.sentence", { n: "§0§", login: "§1§" }), [
                  portals.length,
                  portals.filter((portal) => portal.access === "login").length,
                ])
              : t("home.lead")}
          </p>
        </div>
        {canCreate && !firstRun ? (
          <button type="button" className={styles.primaryButton} onClick={() => setCreating(true)}>
            {UI.plus}
            {t("home.newPortal")}
          </button>
        ) : null}
      </header>

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("home.moduleOff")}</p>
          <NavLink to="/module" className={styles.noticeLink}>
            {t("home.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {!canWrite && view ? (
        <p className={styles.readOnly}>{isAdmin ? t("home.followerOnly") : t("home.adminOnly")}</p>
      ) : null}

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {view && moduleOn && view.portals.length > 0 && !view.listening ? (
        <div className={styles.notice} data-tone="warn" role="status">
          <div className={styles.noticeBody}>
            <strong>{t("home.server.notListeningTitle")}</strong>
            <p>{t("home.server.notListeningBody")}</p>
          </div>
        </div>
      ) : null}

      {view && moduleOn && (view.listening || view.portals.length === 0) ? (
        <ReachLine ip={view.serverIpv4} />
      ) : null}

      {view === null ? (
        !error ? <p className={styles.muted}>{t("common.loading")}</p> : null
      ) : firstRun ? (
        <FirstRun
          canWrite={canWrite}
          canCreate={canCreate}
          suggestions={suggestions.length}
          onCreate={() => setCreating(true)}
        />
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
        </div>
      )}

      {suggestions.length > 0 && !firstRun && canWrite ? (
        <section className={styles.detected} aria-label={t("home.palette.detected")}>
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

      {view && !firstRun ? (
        <details className={styles.howto}>
          <summary>{t("home.steps.title")}</summary>
          <Steps />
        </details>
      ) : null}

      {creating && view ? (
        <CreatePortalDialog
          ready={view.listening && view.serverIpv4.trim() !== ""}
          portals={portals}
          suggestions={suggestions}
          onClose={(created) => {
            setCreating(false);
            if (created) void load();
          }}
          onEdit={(portal) => {
            setCreating(false);
            window.location.href = designerUrl(portal.id);
          }}
        />
      ) : null}
    </div>
  );
}

/** Where portals are reachable. The address is detected by the server. */
function ReachLine({ ip }: { ip: string }) {
  const { t } = useI18n();
  const detected = ip.trim() !== "";
  return (
    <p className={styles.reach} data-pending={!detected || undefined}>
      <span className={styles.dot} data-state={detected ? "up" : "none"} aria-hidden="true" />
      <span>{detected ? t("home.reach.ok", { ip }) : t("home.reach.detecting")}</span>
      <InfoHint label={t("home.reach.label")} text={t("home.reach.hint")} />
    </p>
  );
}

function Steps() {
  const { t } = useI18n();
  const steps: Array<[MessageKey, MessageKey]> = [
    ["home.steps.1.title", "home.steps.1.body"],
    ["home.steps.2.title", "home.steps.2.body"],
    ["home.steps.3.title", "home.steps.3.body"],
  ];
  return (
    <ol className={styles.steps}>
      {steps.map(([title, body], index) => (
        <li key={title} className={styles.step}>
          <span className={styles.stepNum} aria-hidden="true">
            {index + 1}
          </span>
          <span className={styles.stepText}>
            <strong>{t(title)}</strong>
            <span>{t(body)}</span>
          </span>
        </li>
      ))}
    </ol>
  );
}

function FirstRun({
  canWrite,
  canCreate,
  suggestions,
  onCreate,
}: {
  canWrite: boolean;
  canCreate: boolean;
  suggestions: number;
  onCreate: () => void;
}) {
  const { t } = useI18n();
  return (
    <section className={styles.firstRun} aria-labelledby="jh-first-run">
      <div className={styles.firstRunHead}>
        <h2 id="jh-first-run" className={styles.firstRunTitle}>
          {canWrite ? t("home.first.title") : t("home.emptyTitle")}
        </h2>
        <p className={styles.muted}>{canWrite ? t("home.first.body") : t("home.emptyBody")}</p>
      </div>
      <Steps />
      {canCreate ? (
        <div className={styles.firstRunAction}>
          <button type="button" className={styles.primaryButton} data-size="lg" onClick={onCreate}>
            {UI.plus}
            {t("home.first.create")}
          </button>
          {suggestions > 0 ? (
            <span className={styles.muted}>
              {suggestions === 1
                ? t("home.first.detectedOne")
                : t("home.first.detected", { n: suggestions })}
            </span>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}

/** Small copy button with a short confirmation. */
export function CopyButton({ value, label }: { value: string; label: string }) {
  const { t } = useI18n();
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const timer = window.setTimeout(() => setDone(false), 1600);
    return () => window.clearTimeout(timer);
  }, [done]);
  return (
    <button
      type="button"
      className={styles.iconButton}
      data-done={done || undefined}
      aria-label={done ? t("home.copied") : label}
      title={done ? t("home.copied") : label}
      onClick={() => {
        void copyText(value).then(setDone);
      }}
    >
      {done ? UI.check : UI.copy}
      <span className={styles.srOnly} aria-live="polite">
        {done ? t("home.copied") : ""}
      </span>
    </button>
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
  const editTo = `/justhome/${encodeURIComponent(portal.id)}`;
  return (
    <article className={styles.card}>
      <div className={styles.cardHead}>
        <span className={styles.portalMark} data-access={portal.access}>
          {portal.access === "public" ? UI.layout : UI.lock}
        </span>
        <div className={styles.cardIdent}>
          <h2 className={styles.cardName}>
            <Link to={editTo}>{portal.name}</Link>
          </h2>
          <span className={styles.hostRow}>
            <a
              className={styles.hostLink}
              href={portalUrl(portal.host, portal.localTls)}
              target="_blank"
              rel="noreferrer noopener"
              title={t("home.openPortal")}
            >
              <span className={styles.hostText}>{portal.host}</span>
              {UI.external}
            </a>
            <CopyButton value={portalUrl(portal.host, portal.localTls)} label={t("home.copy")} />
          </span>
        </div>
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
        {portal.localTls ? (
          <span className={styles.tag} data-tone="ok">
            {UI.lock}
            HTTPS
          </span>
        ) : null}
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
      <div className={styles.cardActions}>
        {canWrite ? (
          <>
            <Link
              to={editTo}
              className={styles.ghostButton}
              data-compact
              aria-label={`${t("home.settings")}: ${portal.name}`}
              title={t("home.settingsHint")}
            >
              {UI.settings}
              <span>{t("home.settings")}</span>
            </Link>
            <a
              href={designerUrl(portal.id)}
              className={styles.ghostButton}
              data-compact
              aria-label={`${t("home.edit")}: ${portal.name}`}
              title={t("home.designHint")}
            >
              {UI.edit}
              <span>{t("home.edit")}</span>
            </a>
          </>
        ) : (
          <Link
            to={editTo}
            className={styles.ghostButton}
            data-compact
            aria-label={`${t("home.view")}: ${portal.name}`}
            title={t("home.view")}
          >
            {UI.external}
            <span>{t("home.view")}</span>
          </Link>
        )}
      </div>
    </article>
  );
}

function CreatePortalDialog({
  ready,
  portals,
  suggestions,
  onClose,
  onEdit,
}: {
  ready: boolean;
  portals: HomePortal[];
  suggestions: HomeSuggestion[];
  onClose: (created: boolean) => void;
  onEdit: (portal: HomePortal) => void;
}) {
  const { t } = useI18n();
  const symbols = useHomeSymbols();
  const [name, setName] = useState("");
  const [access, setAccess] = useState<HomeAccess>("public");
  const [users, setUsers] = useState<string[]>([]);
  const [prefill, setPrefill] = useState(suggestions.length > 0);
  const [touched, setTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<HomePortal | null>(null);
  const userList = useUserList(access === "login");
  const nameId = useId();
  const nameHint = useId();
  const nameRef = useRef<HTMLInputElement>(null);
  const doneRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (created) doneRef.current?.focus();
  }, [created]);

  // Port 80 may only start with the first portal: re-check for a few seconds.
  const [live, setLive] = useState(ready);
  useEffect(() => {
    if (!created || live) return;
    let tries = 0;
    const timer = window.setInterval(() => {
      tries += 1;
      api
        .home()
        .then((next) => {
          if (next.listening && next.serverIpv4.trim() !== "") setLive(true);
        })
        .catch(() => {
          // Keep the pending text.
        });
      if (tries >= 8) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [created, live]);

  // After the modal moved focus to its first control.
  useEffect(() => {
    const frame = window.requestAnimationFrame(() => nameRef.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, []);

  const cleanName = name.trim();
  const nameIssue: MessageKey | null = !cleanName
    ? "home.err.nameEmpty"
    : Array.from(cleanName).length > HOME_LIMITS.title
      ? "home.err.titleLong"
      : null;
  const preview = cleanName ? predictHost(cleanName, portals) : null;


  async function submit(event: FormEvent) {
    event.preventDefault();
    setTouched(true);
    if (nameIssue || busy) return;
    setBusy(true);
    setError(null);
    try {
      const entries = prefill
        ? await entriesFromSuggestions(suggestions.slice(0, HOME_LIMITS.entries), symbols)
        : [];
      const portal = await api.createHomePortal({
        name: cleanName,
        host: "",
        access,
        users: access === "login" ? users : [],
        sections: [
          {
            id: "",
            title: t("home.defaultSection"),
            entries: entries.map((entry) => ({ ...entry, id: "" })),
          },
        ],
      });
      setCreated(portal);
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  if (created) {
    const url = portalUrl(created.host);
    return (
      <Modal open onClose={() => onClose(true)} title={t("home.done.title")} variant="wide">
        <div className={styles.done}>
          <span className={styles.doneMark} aria-hidden="true">
            {UI.check}
          </span>
          <p className={styles.doneLead}>
            {live
              ? t("home.done.body", { name: created.name })
              : t("home.done.bodyPending", { name: created.name })}
          </p>
          <div className={styles.addressBox} ref={doneRef} tabIndex={-1} aria-live="polite">
            <span className={styles.addressValue}>{created.host}</span>
            <span className={styles.addressActions}>
              <CopyButton value={url} label={t("home.copy")} />
              <a className={styles.smallButton} href={url} target="_blank" rel="noreferrer noopener">
                {UI.external}
                {t("home.open")}
              </a>
            </span>
          </div>
          <p className={styles.fieldHint}>{t("home.done.note")}</p>
          <div className={styles.dialogActions}>
            <button type="button" className={styles.ghostButton} onClick={() => onClose(true)}>
              {t("home.done.later")}
            </button>
            <button type="button" className={styles.primaryButton} onClick={() => onEdit(created)}>
              {entryCount(created) > 0 ? t("home.done.arrange") : t("home.done.edit")}
            </button>
          </div>
        </div>
      </Modal>
    );
  }

  const names = suggestions.slice(0, 4).map((item) => item.name).join(", ");

  return (
    <Modal open onClose={() => onClose(false)} title={t("home.create.title")} variant="wide">
      <form className={styles.dialogForm} onSubmit={submit} noValidate>
        <div className={styles.formField}>
          <label className={styles.fieldLabel} htmlFor={nameId}>
            {t("home.portal.name")}
          </label>
          <input
            id={nameId}
            ref={nameRef}
            className={styles.input}
            data-size="lg"
            value={name}
            maxLength={HOME_LIMITS.title}
            placeholder={t("home.portal.namePlaceholder")}
            autoComplete="off"
            aria-describedby={nameHint}
            aria-invalid={(touched && nameIssue) ? true : undefined}
            data-invalid={(touched && nameIssue) || undefined}
            onChange={(e) => setName(e.target.value)}
          />
          {touched && nameIssue ? (
            <span id={nameHint} className={styles.fieldError}>
              {t(nameIssue)}
            </span>
          ) : (
            <span id={nameHint} className={styles.addressPreview}>
              {preview ? (
                <>
                  {t("home.create.addressPreview")}
                  <span className={styles.mono}>{preview}</span>
                </>
              ) : (
                t("home.create.addressAuto")
              )}
            </span>
          )}
        </div>

        <div className={styles.formField}>
          <span className={styles.fieldLabel} id={`${nameId}-who`}>
            {t("home.create.who")}
          </span>
          <AccessChoice value={access} onChange={setAccess} labelledBy={`${nameId}-who`} />
        </div>

        {access === "login" ? (
          <UserPicker users={users} list={userList} onChange={setUsers} />
        ) : null}

        {suggestions.length > 0 ? (
          <label className={styles.checkCard}>
            <input
              type="checkbox"
              checked={prefill}
              onChange={(e) => setPrefill(e.target.checked)}
            />
            <span className={styles.checkCardText}>
              <strong>
                {suggestions.length === 1
                  ? t("home.create.prefillOne")
                  : t("home.create.prefill", { n: suggestions.length })}
              </strong>
              <span className={styles.fieldHint}>
                {t("home.create.prefillHint", {
                  names: suggestions.length > 4 ? `${names}, …` : names,
                })}
              </span>
            </span>
          </label>
        ) : null}

        {error ? (
          <p className={styles.banner} role="alert">
            {error}
          </p>
        ) : null}
        <div className={styles.dialogActions}>
          <button type="button" className={styles.ghostButton} onClick={() => onClose(false)}>
            {t("home.cancel")}
          </button>
          <button type="submit" className={styles.primaryButton} disabled={busy}>
            {busy ? t("home.create.busy") : t("home.create.submit")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Two large radio cards: open to the home network, or login required. */
export function AccessChoice({
  value,
  onChange,
  disabled,
  compact,
  labelledBy,
}: {
  value: HomeAccess;
  onChange: (next: HomeAccess) => void;
  disabled?: boolean;
  compact?: boolean;
  labelledBy?: string;
}) {
  const { t } = useI18n();
  const group = useId();
  const options: Array<{ id: HomeAccess; icon: ReactNode; title: MessageKey; body: MessageKey }> = [
    { id: "public", icon: UI.globe, title: "home.access.public", body: "home.access.publicHint" },
    { id: "login", icon: UI.lock, title: "home.access.login", body: "home.access.loginHint" },
  ];
  return (
    <div
      className={styles.choices}
      data-compact={compact || undefined}
      role="radiogroup"
      aria-labelledby={labelledBy}
      aria-label={labelledBy ? undefined : t("home.portal.access")}
    >
      {options.map((option) => (
        <label
          key={option.id}
          className={styles.choice}
          data-on={value === option.id || undefined}
          data-kind={option.id}
        >
          <input
            type="radio"
            name={group}
            value={option.id}
            aria-label={t(option.title)}
            checked={value === option.id}
            disabled={disabled}
            onChange={() => onChange(option.id)}
          />
          <span className={styles.choiceIcon} aria-hidden="true">
            {option.icon}
          </span>
          <span className={styles.choiceText}>
            <strong>{t(option.title)}</strong>
            <span>{t(option.body)}</span>
          </span>
          <span className={styles.choiceTick} aria-hidden="true">
            {UI.check}
          </span>
        </label>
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

/** Who may sign in to a login portal. Empty list = every JustDNS user. */
export function UserPicker({
  users,
  list,
  onChange,
  disabled,
}: {
  users: string[];
  list: UserInfo[] | "unavailable" | null;
  onChange: (next: string[]) => void;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  const titleId = useId();

  if (list === null) {
    return (
      <div className={styles.formField}>
        <span className={styles.fieldLabel}>{t("home.users.title")}</span>
        <span className={styles.muted}>{t("common.loading")}</span>
      </div>
    );
  }

  if (list === "unavailable") {
    return (
      <div className={styles.formField}>
        <span className={styles.fieldLabel}>{t("home.users.title")}</span>
        <p className={styles.fieldHint}>
          {users.length > 0
            ? t("home.visible.users", { names: users.join(", ") })
            : t("home.users.unavailable")}
        </p>
      </div>
    );
  }

  const listed = list.map((user) => user.username);
  const gone = users.filter((name) => !listed.includes(name));
  const all = users.length === 0;
  const isOn = (name: string) => all || users.includes(name);
  const onCount = all ? listed.length : users.length;

  function toggle(name: string) {
    if (all) {
      onChange(listed.filter((item) => item !== name));
      return;
    }
    const next = users.includes(name) ? users.filter((item) => item !== name) : [...users, name];
    if (next.length === 0) return;
    onChange(listed.every((item) => next.includes(item)) ? [] : next);
  }

  return (
    <div className={styles.formField} role="group" aria-labelledby={titleId}>
      <span className={styles.fieldLabel} id={titleId}>
        {t("home.users.title")}
        <InfoHint label={t("home.users.title")} text={t("home.users.info")} />
      </span>
      <ul className={styles.userList}>
        {list.map((user) => {
          const on = isOn(user.username);
          const last = on && onCount === 1;
          return (
            <li key={user.username}>
              <label className={styles.userRow} data-on={on || undefined}>
                <input
                  type="checkbox"
                  checked={on}
                  disabled={disabled || last}
                  title={last ? t("home.users.lastOne") : undefined}
                  onChange={() => toggle(user.username)}
                />
                <span className={styles.avatar} aria-hidden="true">
                  {Array.from(user.username)[0]?.toUpperCase()}
                </span>
                <span className={styles.userName}>{user.username}</span>
                <span className={styles.tag} data-tone={user.role === "portal" ? "info" : undefined}>
                  {t(ROLE_KEYS[user.role] ?? "users.roleViewer")}
                </span>
              </label>
            </li>
          );
        })}
        {gone.map((name) => (
          <li key={name}>
            <label className={styles.userRow} data-on>
              <input
                type="checkbox"
                checked
                disabled={disabled || users.length === 1}
                onChange={() => onChange(users.filter((item) => item !== name))}
              />
              <span className={styles.avatar} aria-hidden="true">
                {Array.from(name)[0]?.toUpperCase()}
              </span>
              <span className={styles.userName}>{name}</span>
              <span className={styles.tag}>{t("home.users.gone")}</span>
            </label>
          </li>
        ))}
      </ul>
      <span className={styles.fieldHint}>
        {all ? t("home.users.all") : t("home.users.some", { n: users.length })}
      </span>
    </div>
  );
}
