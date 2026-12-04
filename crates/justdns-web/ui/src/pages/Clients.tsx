import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { WriteGuard } from "../components/WriteGuard";
import { useAuth } from "../state/auth";
import {
  EffectiveLists,
  PolicyDeltaEditor,
  effectiveLists,
  isEmptyDelta,
  serviceObjects,
} from "../components/PolicyDeltaEditor";
import {
  ApiError,
  api,
  emptyDelta,
  type ClientRow,
  type ClientsView,
  type DeviceShare,
  type DeviceKind,
  type DevicePolicy,
  type DomainCount,
  type Group,
  type ListObject,
  type PolicyDelta,
} from "../lib/api";
import { focusFirst, trapTab } from "../lib/focus";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Clients.module.css";

/** The device kinds, in the order the picker offers them. "other" is last as the
 *  fallback. */
const KINDS: DeviceKind[] = [
  "phone",
  "laptop",
  "desktop",
  "tablet",
  "tv",
  "console",
  "iot",
  "server",
  "printer",
  "router",
  "other",
];

/** Line glyph per device kind. */
const KIND_PATHS: Record<DeviceKind, ReactNode> = {
  phone: (
    <>
      <rect x="7" y="3" width="10" height="18" rx="2.5" />
      <path d="M11 18h2" />
    </>
  ),
  laptop: (
    <>
      <rect x="4.5" y="5" width="15" height="10" rx="1.5" />
      <path d="M2.5 19h19" />
    </>
  ),
  desktop: (
    <>
      <rect x="3" y="4" width="18" height="12" rx="1.5" />
      <path d="M9 20h6M12 16v4" />
    </>
  ),
  tablet: (
    <>
      <rect x="5" y="3" width="14" height="18" rx="2" />
      <path d="M11 18h2" />
    </>
  ),
  tv: (
    <>
      <rect x="2.5" y="5" width="19" height="12" rx="1.5" />
      <path d="M8 21h8" />
    </>
  ),
  console: (
    <>
      <path d="M7 8h10a4 4 0 0 1 4 4v1a3 3 0 0 1-5.2 2l-1-1.1h-5.6l-1 1.1A3 3 0 0 1 3 13v-1a4 4 0 0 1 4-4z" />
      <path d="M8 11v2M7 12h2M15.5 12h.01" />
    </>
  ),
  iot: (
    <>
      <path d="M4 11l8-6 8 6v8a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z" />
      <path d="M9.5 15.5a3.5 3.5 0 0 1 5 0M11.9 18h.2" />
    </>
  ),
  server: (
    <>
      <rect x="4" y="4" width="16" height="7" rx="1.5" />
      <rect x="4" y="13" width="16" height="7" rx="1.5" />
      <path d="M8 7.5h.01M8 16.5h.01" />
    </>
  ),
  printer: (
    <>
      <path d="M7 9V4h10v5" />
      <rect x="3.5" y="9" width="17" height="8" rx="1.5" />
      <path d="M7 14h10v6H7z" />
    </>
  ),
  router: (
    <>
      <rect x="3" y="13" width="18" height="7" rx="1.5" />
      <path d="M7 16.5h.01M11 16.5h.01M15 13l2-7M9 13 7 6" />
    </>
  ),
  other: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M12 8v.01M12 11v5" />
    </>
  ),
};

function KindIcon({ kind }: { kind: DeviceKind }) {
  return (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      {KIND_PATHS[kind] ?? KIND_PATHS.other}
    </svg>
  );
}

function GroupIcon() {
  return (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 3 3 8l9 5 9-5z" />
      <path d="m3 12.5 9 5 9-5" />
      <path d="m3 17 9 5 9-5" />
    </svg>
  );
}

const ICON = {
  plus: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 5v14M5 12h14" />
    </svg>
  ),
  search: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="11" cy="11" r="6.5" />
      <path d="m16 16 4 4" />
    </svg>
  ),
  chevron: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="m9 6 6 6-6 6" />
    </svg>
  ),
  close: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6 6l12 12M18 6 6 18" />
    </svg>
  ),
};

function errorKey(error: unknown): MessageKey {
  if (error instanceof ApiError) {
    if (error.status === 400) return "clients.badInput";
    if (error.status === 404) return "common.notFound";
  }
  return "common.saveFailed";
}

/** A short "seen 2 min ago" phrase from a last-seen timestamp, in the active
 *  language. Mirrors the overview's relative-time wording. */
function lastSeen(ms: number | undefined, t: ReturnType<typeof useI18n>["t"]): string {
  if (ms == null) return t("clients.neverSeen");
  const seconds = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (seconds < 5) return t("time.justNow");
  if (seconds < 60) return t("time.secondsAgo", { n: seconds });
  const minutes = Math.round(seconds / 60);
  if (minutes === 1) return t("time.oneMinuteAgo");
  if (minutes < 60) return t("time.minutesAgo", { n: minutes });
  const hours = Math.round(minutes / 60);
  return hours === 1 ? t("time.oneHourAgo") : t("time.hoursAgo", { n: hours });
}

/** Translated sentence with its numbers set in bold. Placeholders arrive as
 *  §0§, §1§ … and are swapped for the given nodes. */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

/** Policy label of a known device: its group, own rules, or nothing. */
function policyOf(row: ClientRow, groups: Group[], t: ReturnType<typeof useI18n>["t"]): string | null {
  if (!row.known) return null;
  if (row.group) return groups.find((g) => g.id === row.group)?.name ?? t("clients.groupGone");
  if (row.policy && !isEmptyDelta(row.policy)) return t("clients.ownPolicy");
  return null;
}

/** Right-hand drawer on desktop, bottom sheet on phones. Escape and the scrim
 *  close it; Tab stays inside while open. `paused` hands keys to a dialog on top. */
function SidePanel({
  label,
  onClose,
  paused,
  children,
}: {
  label: string;
  onClose: () => void;
  paused?: boolean;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const ref = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    const node = ref.current;
    const restore = document.activeElement as HTMLElement | null;
    focusFirst(node);
    function onKey(event: KeyboardEvent) {
      if (pausedRef.current) return;
      if (event.key === "Escape") {
        onCloseRef.current();
        return;
      }
      if (node && trapTab(node, event)) event.preventDefault();
    }
    document.addEventListener("keydown", onKey);
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
      restore?.focus();
    };
  }, []);

  return createPortal(
    <>
      <div className={styles.scrim} onClick={onClose} aria-hidden="true" />
      <div ref={ref} className={styles.panel} role="dialog" aria-modal="true" aria-label={label}>
        <button
          type="button"
          className={styles.panelClose}
          onClick={onClose}
          aria-label={t("clients.panelClose")}
        >
          {ICON.close}
        </button>
        {children}
      </div>
    </>,
    document.body,
  );
}

type Tab = "devices" | "groups";

export function Clients() {
  const { t, locale } = useI18n();
  const { canEdit } = useAuth();
  const nf = useRef(new Intl.NumberFormat(locale));
  nf.current = new Intl.NumberFormat(locale);

  const [view, setView] = useState<ClientsView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());

  const [tab, setTab] = useState<Tab>("devices");
  const [query, setQuery] = useState("");

  // The add/name composer at the top of the device card.
  const [composerOpen, setComposerOpen] = useState(false);
  const [target, setTarget] = useState("");
  const [name, setName] = useState("");
  const [kind, setKind] = useState<DeviceKind>("other");
  const [note, setNote] = useState("");
  const nameRef = useRef<HTMLInputElement>(null);

  // Device in the side panel, and whether it shows the editor.
  const [selected, setSelected] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState<ClientRow | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    api
      .clients(controller.signal)
      .then(setView)
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(t("clients.loadFailed"));
      });
    return () => controller.abort();
  }, [t]);

  // Blocked share per device over 24 h, refreshed each minute.
  const [shares, setShares] = useState<Map<string, DeviceShare>>(new Map());
  useEffect(() => {
    const controller = new AbortController();
    const load = () =>
      api
        .clientsShare(controller.signal)
        .then((view) => setShares(new Map(view.devices.map((d) => [d.target, d]))))
        .catch(() => undefined);
    load();
    const timer = window.setInterval(load, 60_000);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (composerOpen) nameRef.current?.focus();
  }, [composerOpen]);

  function mark(key: string, on: boolean) {
    setPending((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }

  async function run(key: string, action: () => Promise<ClientsView>): Promise<boolean> {
    mark(key, true);
    setError(null);
    try {
      setView(await action());
      return true;
    } catch (err) {
      setError(t(errorKey(err)));
      return false;
    } finally {
      mark(key, false);
    }
  }

  function resetForm() {
    setTarget("");
    setName("");
    setKind("other");
    setNote("");
  }

  function submitAdd(event: FormEvent) {
    event.preventDefault();
    if (target.trim() === "" || name.trim() === "") return;
    run("add", () => api.setClient(target.trim(), name.trim(), kind, note.trim() || undefined)).then(
      (ok) => {
        if (ok) {
          resetForm();
          setComposerOpen(false);
        }
      },
    );
  }

  /** Pre-fill the composer from an unnamed client's address and focus the name
   *  field, so naming a seen device is one click plus a word. */
  function startNaming(row: ClientRow) {
    setSelected(null);
    setEditing(false);
    setTab("devices");
    setTarget(row.target);
    setName("");
    setKind("other");
    setNote("");
    setComposerOpen(true);
    window.requestAnimationFrame(() => {
      nameRef.current?.focus();
      nameRef.current?.scrollIntoView({ block: "center", behavior: "smooth" });
    });
  }

  function openNew() {
    resetForm();
    setTab("devices");
    setComposerOpen(true);
    nameRef.current?.focus();
  }

  const activeMinutes = view ? Math.max(1, Math.round(view.activeWindowSecs / 60)) : 5;
  const clients = view?.clients ?? [];
  const knownCount = clients.filter((row) => row.known).length;
  const activeCount = clients.filter((row) => row.active).length;
  const maxCount = clients.reduce((max, row) => Math.max(max, row.count), 0);
  const needle = query.trim().toLowerCase();
  const shown = needle
    ? clients.filter((row) =>
        [row.name, row.target, row.note].some((v) => v?.toLowerCase().includes(needle)),
      )
    : clients;
  const selectedRow = selected ? clients.find((row) => row.target === selected) : undefined;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>
            {t("clients.title")}
            <InfoHint label={t("clients.title")} text={t("clients.hint")} />
          </h1>
          <p className={styles.say}>
            {view
              ? rich(t(knownCount === 1 ? "clients.sentenceOne" : "clients.sentence", { known: "§0§", active: "§1§", seen: "§2§" }), [
                  nf.current.format(knownCount),
                  nf.current.format(activeCount),
                  nf.current.format(clients.length),
                ])
              : t("clients.lead")}
          </p>
        </div>
        {canEdit && view ? (
          <div className={styles.headActions}>
            <button type="button" className={styles.btn} onClick={openNew}>
              {ICON.plus}
              {t("clients.composerOpen")}
            </button>
          </div>
        ) : null}
      </header>

      {error && (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      )}

      {view ? (
        <div className={styles.tools}>
          <div className={styles.seg} role="group" aria-label={t("clients.title")}>
            <button type="button" aria-pressed={tab === "devices"} onClick={() => setTab("devices")}>
              {t("clients.devicesTitle")}
              <span className={styles.ct}>{nf.current.format(clients.length)}</span>
            </button>
            <button type="button" aria-pressed={tab === "groups"} onClick={() => setTab("groups")}>
              {t("groups.title")}
              <span className={styles.ct}>{nf.current.format(view.groups.length)}</span>
            </button>
          </div>
          {tab === "devices" && clients.length > 0 ? (
            <label className={styles.search}>
              {ICON.search}
              <input
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={t("clients.searchPlaceholder")}
                aria-label={t("clients.searchPlaceholder")}
                autoComplete="off"
                spellCheck={false}
              />
            </label>
          ) : null}
        </div>
      ) : null}

      {view && tab === "groups" ? (
        <WriteGuard>
          <GroupsSection view={view} run={run} pending={pending} />
        </WriteGuard>
      ) : null}

      {tab === "devices" ? (
        <section className={styles.card} aria-label={t("clients.devicesTitle")}>
          {composerOpen ? (
            <WriteGuard>
              <form className={styles.composer} onSubmit={submitAdd}>
                <div className={styles.composerHead}>
                  <h2 className={styles.composerTitle}>{t("clients.composerTitle")}</h2>
                  <p className={styles.composerSub}>{t("clients.composerSub")}</p>
                </div>
                <div className={styles.composerRow}>
                  <input
                    className={`${styles.inp} ${styles.mono}`}
                    value={target}
                    onChange={(event) => setTarget(event.target.value)}
                    placeholder={t("clients.targetPlaceholderAdd")}
                    aria-label={t("clients.targetAria")}
                    autoComplete="off"
                    spellCheck={false}
                  />
                  <input
                    ref={nameRef}
                    className={styles.inp}
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                    placeholder={t("clients.namePlaceholder")}
                    aria-label={t("clients.nameAria")}
                    autoComplete="off"
                  />
                  <select
                    className={styles.select}
                    value={kind}
                    onChange={(event) => setKind(event.target.value as DeviceKind)}
                    aria-label={t("clients.kindAria")}
                  >
                    {KINDS.map((k) => (
                      <option key={k} value={k}>
                        {t(`clients.kind.${k}` as MessageKey)}
                      </option>
                    ))}
                  </select>
                </div>
                <div className={styles.composerRow}>
                  <input
                    className={styles.inp}
                    value={note}
                    onChange={(event) => setNote(event.target.value)}
                    placeholder={t("clients.notePlaceholder")}
                    aria-label={t("clients.noteAria")}
                    autoComplete="off"
                  />
                  <div className={styles.composerActions}>
                    <button
                      type="button"
                      className={styles.btnGhost}
                      onClick={() => {
                        resetForm();
                        setComposerOpen(false);
                      }}
                    >
                      {t("clients.cancel")}
                    </button>
                    <button
                      className={styles.btn}
                      type="submit"
                      disabled={pending.has("add") || target.trim() === "" || name.trim() === ""}
                      data-busy={pending.has("add") || undefined}
                    >
                      {t("clients.add")}
                    </button>
                  </div>
                </div>
              </form>
            </WriteGuard>
          ) : null}

          {view === null ? (
            error ? null : (
              <div className={styles.skeleton} aria-hidden="true">
                <i />
                <i />
                <i />
              </div>
            )
          ) : clients.length === 0 ? (
            <div className={styles.empty}>
              <svg className={styles.art} viewBox="0 0 120 60" aria-hidden="true">
                <rect x="14" y="14" width="40" height="26" rx="3" />
                <path d="M26 48h16M34 40v8" />
                <rect x="70" y="10" width="20" height="36" rx="4" />
                <path d="M78 41h4" />
                <path d="M96 30h10M101 25v10" />
              </svg>
              <h3>{t("clients.emptyTitle")}</h3>
              <p>{t("clients.empty")}</p>
              {canEdit && !composerOpen ? (
                <button type="button" className={styles.btn} onClick={openNew}>
                  {ICON.plus}
                  {t("clients.composerOpen")}
                </button>
              ) : null}
            </div>
          ) : shown.length === 0 ? (
            <div className={styles.empty} data-size="sm">
              <h3>{t("clients.noMatchTitle")}</h3>
              <p>{t("clients.noMatch", { q: query.trim() })}</p>
              <button type="button" className={styles.btnGhost} onClick={() => setQuery("")}>
                {t("clients.clearSearch")}
              </button>
            </div>
          ) : (
            <>
              <div className={styles.thead} aria-hidden="true">
                <span />
                <span>{t("clients.colDevice")}</span>
                <span>{t("clients.colQueries")}</span>
                <span>{t("clients.colPolicy")}</span>
                <span className={styles.right}>{t("clients.colSeen")}</span>
                <span />
              </div>
              <ul className={styles.rows}>
                {shown.map((row) => {
                  const policy = policyOf(row, view.groups, t);
                  const share = maxCount > 0 ? row.count / maxCount : 0;
                  return (
                    <li key={row.target} className={styles.rowItem}>
                      <button
                        type="button"
                        className={styles.row}
                        aria-pressed={selected === row.target}
                        aria-label={`${row.name ?? t("clients.unnamed")}, ${row.target}`}
                        onClick={() => {
                          setSelected(row.target);
                          setEditing(false);
                        }}
                      >
                        <span className={styles.glyph} data-known={row.known || undefined}>
                          <KindIcon kind={row.kind} />
                          {row.active ? (
                            <span className={styles.live} title={t("clients.active")} />
                          ) : null}
                        </span>
                        <span className={styles.who}>
                          {row.known ? (
                            <b className={styles.name}>{row.name}</b>
                          ) : (
                            <b className={styles.unnamed}>{t("clients.unnamed")}</b>
                          )}
                          <span className={styles.sub}>
                            <span className={styles.mono}>{row.target}</span>
                            {row.note ? <span className={styles.note}>{row.note}</span> : null}
                          </span>
                        </span>
                        <span className={styles.load}>
                          <span className={styles.num}>
                            {t("clients.queries", { n: nf.current.format(row.count) })}
                          </span>
                          <span className={styles.share} aria-hidden="true">
                            <i style={{ transform: `scaleX(${share})` }} />
                          </span>
                          <BlockedShare share={shares.get(row.target)} />
                        </span>
                        <span className={styles.policyCell}>
                          {policy ? (
                            <span className={styles.chip} data-tone={row.group ? "group" : "own"}>
                              {policy}
                            </span>
                          ) : (
                            <span className={styles.faint}>
                              {row.known ? t("clients.policyDefault") : " "}
                            </span>
                          )}
                        </span>
                        <span className={styles.seen} data-active={row.active || undefined}>
                          {row.active ? t("clients.activeNow") : lastSeen(row.lastSeenMs, t)}
                        </span>
                        <span className={styles.chev} aria-hidden="true">
                          {ICON.chevron}
                        </span>
                      </button>
                      {!row.known && canEdit ? (
                        <button
                          type="button"
                          className={styles.nameButton}
                          onClick={() => startNaming(row)}
                          aria-label={`${t("clients.nameThis")}: ${row.target}`}
                        >
                          {t("clients.nameThis")}
                        </button>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            </>
          )}
        </section>
      ) : null}

      {tab === "devices" && view ? (
        <p className={styles.foot}>{t("clients.activeWindowHint", { minutes: activeMinutes })}</p>
      ) : null}

      {selectedRow && view ? (
        <SidePanel
          label={selectedRow.name ?? selectedRow.target}
          paused={confirming !== null}
          onClose={() => {
            setSelected(null);
            setEditing(false);
          }}
        >
          {editing && selectedRow.known && canEdit ? (
            <ClientEditor
              row={selectedRow}
              lists={view.lists}
              services={serviceObjects(view.services)}
              groups={view.groups}
              busy={pending.has(`edit:${selectedRow.target}`)}
              onCancel={() => setEditing(false)}
              onSave={(nextTarget, nextName, nextKind, nextNote, policy) =>
                run(`edit:${selectedRow.target}`, () =>
                  api.editClient(selectedRow.target, nextTarget, nextName, nextKind, nextNote, policy),
                ).then((ok) => {
                  if (!ok) return;
                  setEditing(false);
                  setSelected(nextTarget);
                })
              }
            />
          ) : (
            <ClientDetail
              row={selectedRow}
              policy={policyOf(selectedRow, view.groups, t)}
              canEdit={canEdit}
              count={nf.current.format(selectedRow.count)}
              onEdit={() => setEditing(true)}
              onRemove={() => setConfirming(selectedRow)}
              onName={() => startNaming(selectedRow)}
            />
          )}
        </SidePanel>
      ) : null}

      {confirming && (
        <ConfirmDialog
          title={t("clients.removeConfirmTitle")}
          body={t("clients.removeConfirmBody", { name: confirming.name ?? confirming.target })}
          confirmLabel={t("clients.removeConfirm")}
          cancelLabel={t("clients.cancel")}
          busy={pending.has(`remove:${confirming.target}`)}
          onConfirm={() =>
            run(`remove:${confirming.target}`, () => api.removeClient(confirming.target)).then(
              (ok) => {
                if (!ok) return;
                setConfirming(null);
                setSelected(null);
              },
            )
          }
          onCancel={() => setConfirming(null)}
        />
      )}
    </div>
  );
}

/** Panel content for one device: who it is, what it did, what applies. */
/** "x % geblockt" over 24 h with a thin bar; nothing without lookups. */
function BlockedShare({ share }: { share: DeviceShare | undefined }) {
  const { t, locale } = useI18n();
  if (!share || share.total === 0) return null;
  const ratio = share.blocked / share.total;
  const pct = new Intl.NumberFormat(locale, { maximumFractionDigits: ratio > 0 && ratio < 0.01 ? 1 : 0 }).format(
    ratio * 100,
  );
  return (
    <span
      className={styles.blockedShare}
      title={t("clients.blockedShareHint", { blocked: share.blocked, total: share.total })}
    >
      <span className={styles.blockedText}>{t("clients.blockedShare", { pct })}</span>
      <span className={styles.blockedBar} aria-hidden="true">
        <i style={{ transform: `scaleX(${ratio})` }} />
      </span>
    </span>
  );
}

function ClientDetail({
  row,
  policy,
  canEdit,
  count,
  onEdit,
  onRemove,
  onName,
}: {
  row: ClientRow;
  policy: string | null;
  canEdit: boolean;
  count: string;
  onEdit: () => void;
  onRemove: () => void;
  onName: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.panelBody}>
      <div className={styles.panelHead}>
        <span className={styles.glyph} data-size="lg" data-known={row.known || undefined}>
          <KindIcon kind={row.kind} />
          {row.active ? <span className={styles.live} /> : null}
        </span>
        <div className={styles.panelIdent}>
          <h2 className={styles.panelTitle}>{row.known ? row.name : t("clients.unnamed")}</h2>
          <p className={styles.panelAddr}>{row.target}</p>
        </div>
      </div>

      <p className={styles.panelSay}>
        {row.active
          ? t(row.count === 1 ? "clients.detailActiveOne" : "clients.detailActive", { n: count })
          : t(row.count === 1 ? "clients.detailSeenOne" : "clients.detailSeen", { n: count, when: lastSeen(row.lastSeenMs, t) })}
      </p>

      <div className={styles.panelActions}>
        {!canEdit ? null : row.known ? (
          <>
            <button type="button" className={styles.btn} onClick={onEdit}>
              {t("clients.editTitle")}
            </button>
            <button type="button" className={styles.btnDanger} onClick={onRemove}>
              {t("clients.removeTitle")}
            </button>
          </>
        ) : (
          <button type="button" className={styles.btn} onClick={onName}>
            {t("clients.nameThis")}
          </button>
        )}
      </div>

      <dl className={styles.meta}>
        <dt>{t("clients.kindAria")}</dt>
        <dd>{t(`clients.kind.${row.kind}` as MessageKey)}</dd>
        <dt>{t("clients.colPolicy")}</dt>
        <dd>{policy ?? (row.known ? t("clients.policyDefault") : t("clients.policyUnnamed"))}</dd>
        <dt>{t("clients.colSeen")}</dt>
        <dd>{row.active ? t("clients.activeNow") : lastSeen(row.lastSeenMs, t)}</dd>
        {row.note ? (
          <>
            <dt>{t("clients.noteAria")}</dt>
            <dd>{row.note}</dd>
          </>
        ) : null}
      </dl>

      {!row.isRange ? <ClientTopDomains client={row.target} /> : null}
    </div>
  );
}

/** The domains a single client looked up most over the last 24 hours. Fetched
 *  when the panel opens; a never-seen client shows an empty note. The stored name
 *  is fully qualified (trailing dot), trimmed for display here. */
function ClientTopDomains({ client }: { client: string }) {
  const { t, locale } = useI18n();
  const nf = useRef(new Intl.NumberFormat(locale));
  nf.current = new Intl.NumberFormat(locale);
  const [rows, setRows] = useState<DomainCount[] | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    setFailed(false);
    setRows(null);
    api
      .topDomains(client, 10, controller.signal)
      .then(setRows)
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => controller.abort();
  }, [client]);

  const top = rows?.reduce((max, row) => Math.max(max, row.count), 0) ?? 0;

  return (
    <section className={styles.topDomains} aria-label={t("clients.topDomainsTitle")}>
      <h3 className={styles.panelSection}>{t("clients.topDomainsTitle")}</h3>
      {failed ? (
        <p className={styles.faintLine}>{t("clients.topDomainsFailed")}</p>
      ) : rows === null ? (
        <p className={styles.faintLine}>{t("common.loading")}</p>
      ) : rows.length === 0 ? (
        <p className={styles.faintLine}>{t("clients.topDomainsEmpty")}</p>
      ) : (
        <ol className={styles.rank}>
          {rows.map((row) => (
            <li key={row.domain}>
              <span className={styles.rankLine}>
                <span className={styles.rankName}>{row.domain.replace(/\.$/, "")}</span>
                <span className={styles.rankCount}>{nf.current.format(row.count)}</span>
              </span>
              <span className={styles.share} data-wide aria-hidden="true">
                <i style={{ transform: `scaleX(${top > 0 ? row.count / top : 0})` }} />
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/** The device editor in the side panel: identity, group and the device's own
 *  filtering policy. */
function ClientEditor({
  row,
  lists,
  services,
  groups,
  busy,
  onSave,
  onCancel,
}: {
  row: ClientRow;
  lists: ListObject[];
  services: ListObject[];
  groups: Group[];
  busy: boolean;
  onSave: (
    target: string,
    name: string,
    kind: DeviceKind,
    note: string | undefined,
    policy: DevicePolicy,
  ) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const [target, setTarget] = useState(row.target);
  const [name, setName] = useState(row.name ?? "");
  const [kind, setKind] = useState<DeviceKind>(row.kind);
  const [note, setNote] = useState(row.note ?? "");
  const [group, setGroup] = useState<string | null>(row.group ?? null);
  const [delta, setDelta] = useState<PolicyDelta>(row.policy ?? emptyDelta());

  // Lists and services toggle through the same delta, so the inherit/effective
  // maths runs over the two catalogues together.
  const catalogue = [...lists, ...services];
  // A device inherits the global default and, when it has a group, that group's
  // delta on top; the policy editor shows inheritance against that.
  const groupDelta = groups.find((g) => g.id === group)?.policy;
  const inherited = effectiveLists(catalogue, groupDelta ? [groupDelta] : []);
  const active = effectiveLists(catalogue, groupDelta ? [groupDelta, delta] : [delta]);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (target.trim() === "" || name.trim() === "") return;
    onSave(target.trim(), name.trim(), kind, note.trim() || undefined, { group, delta });
  }

  return (
    <form className={styles.editor} onSubmit={submit}>
      <div className={styles.panelHead}>
        <span className={styles.glyph} data-size="lg" data-known>
          <KindIcon kind={kind} />
        </span>
        <div className={styles.panelIdent}>
          <h2 className={styles.panelTitle}>{name.trim() || t("clients.unnamed")}</h2>
          <p className={styles.panelAddr}>{t("clients.editTitle")}</p>
        </div>
      </div>

      <div className={styles.fields}>
        <label className={styles.field}>
          <span className={styles.label}>{t("clients.nameAria")}</span>
          <input
            className={styles.inp}
            value={name}
            onChange={(event) => setName(event.target.value)}
            autoComplete="off"
            autoFocus
          />
        </label>
        <label className={styles.field}>
          <span className={styles.label}>{t("clients.targetAria")}</span>
          <input
            className={`${styles.inp} ${styles.mono}`}
            value={target}
            onChange={(event) => setTarget(event.target.value)}
            autoComplete="off"
            spellCheck={false}
          />
        </label>
        <div className={styles.fieldPair}>
          <label className={styles.field}>
            <span className={styles.label}>{t("clients.kindAria")}</span>
            <select
              className={styles.select}
              value={kind}
              onChange={(event) => setKind(event.target.value as DeviceKind)}
            >
              {KINDS.map((k) => (
                <option key={k} value={k}>
                  {t(`clients.kind.${k}` as MessageKey)}
                </option>
              ))}
            </select>
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{t("clients.groupLabel")}</span>
            <select
              className={styles.select}
              value={group ?? ""}
              onChange={(event) => setGroup(event.target.value || null)}
            >
              <option value="">{t("clients.groupNone")}</option>
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>
          </label>
        </div>
        <label className={styles.field}>
          <span className={styles.label}>{t("clients.noteAria")}</span>
          <input
            className={styles.inp}
            value={note}
            onChange={(event) => setNote(event.target.value)}
            placeholder={t("clients.notePlaceholder")}
            autoComplete="off"
          />
        </label>
      </div>

      <PolicyDeltaEditor
        lists={lists}
        services={services}
        inherited={inherited}
        delta={delta}
        onChange={setDelta}
      />
      <EffectiveLists lists={catalogue} active={active} />

      <div className={styles.panelFoot}>
        <button className={styles.btnGhost} type="button" onClick={onCancel} disabled={busy}>
          {t("clients.cancel")}
        </button>
        <button className={styles.btn} type="submit" disabled={busy} data-busy={busy || undefined}>
          {t("clients.update")}
        </button>
      </div>
    </form>
  );
}

/** The groups card: create groups and edit each group's policy in the side
 *  panel. A group's delta layers on the global default and is inherited by every
 *  device in it. */
function GroupsSection({
  view,
  run,
  pending,
}: {
  view: ClientsView;
  run: (key: string, action: () => Promise<ClientsView>) => Promise<boolean>;
  pending: Set<string>;
}) {
  const { t } = useI18n();
  const { canEdit } = useAuth();
  const [newName, setNewName] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<Group | null>(null);

  // Devices per group, so each group shows how many clients it covers.
  const counts = new Map<string, number>();
  for (const row of view.clients) {
    if (row.known && row.group) counts.set(row.group, (counts.get(row.group) ?? 0) + 1);
  }

  function submitAdd(event: FormEvent) {
    event.preventDefault();
    if (newName.trim() === "") return;
    run("group:add", () => api.addGroup(newName.trim(), emptyDelta())).then((ok) => {
      if (ok) setNewName("");
    });
  }

  const editingGroup = editing ? view.groups.find((g) => g.id === editing) : undefined;

  return (
    <section className={styles.card} aria-label={t("groups.title")}>
      <form className={styles.composer} data-quiet onSubmit={submitAdd}>
        <div className={styles.composerHead}>
          <h2 className={styles.composerTitle}>
            {t("groups.title")}
            <InfoHint label={t("groups.title")} text={t("groups.hint")} />
          </h2>
          <p className={styles.composerSub}>{t("groups.lead")}</p>
        </div>
        <div className={styles.composerRow}>
          <input
            className={styles.inp}
            value={newName}
            onChange={(event) => setNewName(event.target.value)}
            placeholder={t("groups.namePlaceholder")}
            aria-label={t("groups.namePlaceholder")}
            autoComplete="off"
          />
          <button
            className={styles.btn}
            type="submit"
            disabled={pending.has("group:add") || newName.trim() === ""}
            data-busy={pending.has("group:add") || undefined}
          >
            {ICON.plus}
            {t("groups.add")}
          </button>
        </div>
      </form>

      {view.groups.length === 0 ? (
        <div className={styles.empty} data-size="sm">
          <svg className={styles.art} viewBox="0 0 120 60" aria-hidden="true">
            <path d="M60 8 34 22l26 14 26-14z" />
            <path d="m34 32 26 14 26-14" />
            <path d="m34 41 26 14 26-14" />
          </svg>
          <h3>{t("groups.emptyTitle")}</h3>
          <p>{t("groups.empty")}</p>
        </div>
      ) : (
        <ul className={styles.rows}>
          {view.groups.map((group) => {
            const n = counts.get(group.id) ?? 0;
            const own = group.policy && !isEmptyDelta(group.policy);
            return (
              <li key={group.id} className={styles.rowItem}>
                <button
                  type="button"
                  className={styles.row}
                  data-kind="group"
                  aria-pressed={editing === group.id}
                  onClick={() => setEditing(group.id)}
                  disabled={!canEdit}
                >
                  <span className={styles.glyph} data-known>
                    <GroupIcon />
                  </span>
                  <span className={styles.who}>
                    <b className={styles.name}>{group.name}</b>
                    <span className={styles.sub}>{t("groups.deviceCount", { n })}</span>
                  </span>
                  <span className={styles.policyCell}>
                    {own ? (
                      <span className={styles.chip} data-tone="own">
                        {t("clients.ownPolicy")}
                      </span>
                    ) : (
                      <span className={styles.faint}>{t("clients.policyDefault")}</span>
                    )}
                  </span>
                  <span className={styles.chev} aria-hidden="true">
                    {ICON.chevron}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}

      {editingGroup ? (
        <SidePanel
          label={editingGroup.name}
          paused={confirming !== null}
          onClose={() => setEditing(null)}
        >
          <GroupEditor
            group={editingGroup}
            count={counts.get(editingGroup.id) ?? 0}
            lists={view.lists}
            services={serviceObjects(view.services)}
            busy={pending.has(`group:edit:${editingGroup.id}`)}
            onCancel={() => setEditing(null)}
            onRemove={() => setConfirming(editingGroup)}
            onSave={(name, delta) =>
              run(`group:edit:${editingGroup.id}`, () =>
                api.editGroup(editingGroup.id, name, delta),
              ).then((ok) => {
                if (ok) setEditing(null);
              })
            }
          />
        </SidePanel>
      ) : null}

      {confirming && (
        <ConfirmDialog
          title={t("groups.removeConfirmTitle")}
          body={t("groups.removeConfirmBody", { name: confirming.name })}
          confirmLabel={t("clients.removeConfirm")}
          cancelLabel={t("clients.cancel")}
          busy={pending.has(`group:remove:${confirming.id}`)}
          onConfirm={() =>
            run(`group:remove:${confirming.id}`, () => api.removeGroup(confirming.id)).then((ok) => {
              if (!ok) return;
              setConfirming(null);
              setEditing(null);
            })
          }
          onCancel={() => setConfirming(null)}
        />
      )}
    </section>
  );
}

/** The editor for one group: its name and its policy delta, shown against the
 *  global default it inherits. */
function GroupEditor({
  group,
  count,
  lists,
  services,
  busy,
  onSave,
  onCancel,
  onRemove,
}: {
  group: Group;
  count: number;
  lists: ListObject[];
  services: ListObject[];
  busy: boolean;
  onSave: (name: string, delta: PolicyDelta) => void;
  onCancel: () => void;
  onRemove: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(group.name);
  const [delta, setDelta] = useState<PolicyDelta>(group.policy ?? emptyDelta());

  const catalogue = [...lists, ...services];
  const inherited = effectiveLists(catalogue, []);
  const active = effectiveLists(catalogue, [delta]);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") return;
    onSave(name.trim(), delta);
  }

  return (
    <form className={styles.editor} onSubmit={submit}>
      <div className={styles.panelHead}>
        <span className={styles.glyph} data-size="lg" data-known>
          <GroupIcon />
        </span>
        <div className={styles.panelIdent}>
          <h2 className={styles.panelTitle}>{name.trim() || group.name}</h2>
          <p className={styles.panelAddr}>{t("groups.deviceCount", { n: count })}</p>
        </div>
      </div>

      <div className={styles.fields}>
        <label className={styles.field}>
          <span className={styles.label}>{t("groups.namePlaceholder")}</span>
          <input
            className={styles.inp}
            value={name}
            onChange={(event) => setName(event.target.value)}
            autoComplete="off"
            autoFocus
          />
        </label>
      </div>

      <PolicyDeltaEditor
        lists={lists}
        services={services}
        inherited={inherited}
        delta={delta}
        onChange={setDelta}
      />
      <EffectiveLists lists={catalogue} active={active} />

      <div className={styles.panelFoot}>
        <button
          className={styles.btnDanger}
          type="button"
          onClick={onRemove}
          disabled={busy}
          data-push
        >
          {t("clients.removeTitle")}
        </button>
        <button className={styles.btnGhost} type="button" onClick={onCancel} disabled={busy}>
          {t("clients.cancel")}
        </button>
        <button className={styles.btn} type="submit" disabled={busy} data-busy={busy || undefined}>
          {t("clients.update")}
        </button>
      </div>
    </form>
  );
}
