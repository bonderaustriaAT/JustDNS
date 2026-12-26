import {
  Fragment,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type FormEvent,
  type ReactNode,
} from "react";
import { Link, useSearchParams } from "react-router-dom";

import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import { useAuth } from "../state/auth";
import {
  ApiError,
  api,
  type ClientsView,
  type CustomListView,
  type JustListFile,
  type ListEntry,
  type ListKind,
  type ListsView,
  type Preset,
  type SimulateResult,
  type Subscription,
} from "../lib/api";
import { useI18n, type Lang } from "../lib/i18n";
import { usePendingFeedPoll } from "../lib/usePendingFeedPoll";
import type { MessageKey } from "../lib/messages";
import styles from "./Lists.module.css";

type T = ReturnType<typeof useI18n>["t"];

/** Pick the message key for a mutation's failure, shown in the banner. */
function errorKey(error: unknown): MessageKey {
  if (error instanceof ApiError) {
    if (error.status === 400) return "lists.badDomain";
    if (error.status === 404) return "common.notFound";
  }
  return "common.saveFailed";
}

/** Relative time for a feed's last update, e.g. "vor 2 Std.". */
function relativeTime(ms: number, t: T, inSentence = false): string {
  const diff = Date.now() - ms;
  if (diff < 60_000) return inSentence ? t("time.justNow") : t("time.justUpdated");
  const minutes = Math.round(diff / 60_000);
  if (minutes < 60) return t("time.minutesAgo", { n: minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t("time.hoursAgo", { n: hours });
  const days = Math.round(hours / 24);
  return days === 1 ? t("time.oneDayAgo") : t("time.daysAgo", { n: days });
}

/** Server refresh cadence for feeds, see FEED_REFRESH_INTERVAL in main.rs. */
const REFRESH_HOURS = 12;

/** Markers for bold numbers inside a translated sentence. */
const B_OPEN = "\u0002";
const B_CLOSE = "\u0003";
const bold = (value: string | number) => `${B_OPEN}${value}${B_CLOSE}`;

/** Turn marked parts of a translated sentence into <b>. */
function rich(text: string): ReactNode {
  const parts = text.split(new RegExp(`${B_OPEN}(.*?)${B_CLOSE}`, "g"));
  return parts.map((part, index) =>
    index % 2 === 1 ? <b key={index}>{part}</b> : <Fragment key={index}>{part}</Fragment>,
  );
}

/** The catalogue categories in the order the filter and the groups show them. */
const CATEGORY_ORDER: Preset["category"][] = [
  "ads",
  "security",
  "threatip",
  "privacy",
  "bypass",
  "allow",
];

/** Catalogue sort rank: the JustDNS list leads, then the other recommended
 *  picks, then the long tail. Stable sort keeps the curated order per band. */
function presetRank(preset: Preset): number {
  if (preset.key === "justdns-dach") return 0;
  if (preset.recommended) return 1;
  return 2;
}

/** IP lists count addresses, every other kind counts domains. */
function isIpList(item: { kind: ListKind; category?: Preset["category"] }): boolean {
  return item.kind === "blockip" || item.category === "threatip";
}

function kindLabel(kind: ListKind, t: T): string {
  if (kind === "allow") return t("lists.kindAllow");
  if (kind === "blockip") return t("lists.kindBlockIp");
  return t("lists.kindBlock");
}

/** Line icons, same stroke as the shell. */
const GLYPHS = {
  refresh: "M20 11a8 8 0 0 0-14.5-4M4.5 3.5V7H8M4 13a8 8 0 0 0 14.5 4M19.5 20.5V17H16",
  plus: "M12 5v14M5 12h14",
  x: "M6 6l12 12M18 6L6 18",
  alert: "M12 8v5M12 16.5v.01M10.3 3.9 2.6 17.5A2 2 0 0 0 4.3 20.5h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z",
  arrow: "M5 12h14M13 6l6 6-6 6",
  flask: "M9 3h6M10 3v6l-5.5 9.5A1.7 1.7 0 0 0 6 21h12a1.7 1.7 0 0 0 1.5-2.5L14 9V3M7.5 15h9",
  pen: "M17 3a2.83 2.83 0 0 1 4 4L7.5 20.5 2 22l1.5-5.5Z",
  download: "M12 3v12M7 11l5 5 5-5M5 21h14",
  upload: "M12 21V9M7 13l5-5 5 5M5 3h14",
  info: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20ZM12 11v5M12 8h.01",
} as const;

function Glyph({ name }: { name: keyof typeof GLYPHS }) {
  return (
    <svg
      className={styles.glyph}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={GLYPHS[name]} />
    </svg>
  );
}

/** Small horizon drawing for empty states. */
function EmptyArt() {
  return (
    <svg
      className={styles.emptyArt}
      viewBox="0 0 120 60"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <path d="M2 46c18 0 22-14 40-14s20 8 36 8 22-12 40-12" />
      <circle cx="96" cy="14" r="7" />
    </svg>
  );
}

/** A five-pip meter for a list's false-positive risk. */
function RiskMeter({ level }: { level: number }) {
  const { t } = useI18n();
  const clamped = Math.max(1, Math.min(5, level));
  return (
    <span
      className={styles.meter}
      data-level={clamped}
      role="img"
      aria-label={t("risk.aria", { level: t(`risk.${clamped}` as MessageKey) })}
    >
      {[1, 2, 3, 4, 5].map((pip) => (
        <span key={pip} className={styles.pip} data-on={pip <= clamped || undefined} />
      ))}
    </span>
  );
}

/** Longest note we keep, matching the server's cap. */
const NOTE_MAX = 200;

/** Client-side shape check for a rule; URLs and Adblock rules (`@@||x^`,
 *  `||x^`) go through to the server: an allow takes the host, a block
 *  accepts only `||x^` and rejects the rest. */
function looksLikeDomain(value: string): boolean {
  if (value.includes("://")) return true;
  if (value.startsWith("@@") || value.startsWith("||")) return true;
  return /^(\*\.)?[a-z0-9_-]+(\.[a-z0-9_-]+)+\.?$/i.test(value);
}

/** Client-side check for a list URL: http(s) with a host. */
function looksLikeListUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return (url.protocol === "https:" || url.protocol === "http:") && url.hostname.length > 0;
  } catch {
    return false;
  }
}

/** The inline note form a rule row turns into while its note is edited. */
function NoteEditor({
  entry,
  onSave,
  onCancel,
  busy,
}: {
  entry: ListEntry;
  onSave: (note: string) => void;
  onCancel: () => void;
  busy: boolean;
}) {
  const { t } = useI18n();
  const [note, setNote] = useState(entry.note ?? "");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  function submit(event: FormEvent) {
    event.preventDefault();
    onSave(note.trim());
  }

  return (
    <form className={styles.noteEdit} onSubmit={submit}>
      <span className={styles.ruleDomain}>{entry.domain}</span>
      <div className={styles.noteEditRow}>
        <input
          ref={inputRef}
          className={`${styles.input} ${styles.inputSm}`}
          value={note}
          onChange={(event) => setNote(event.target.value)}
          onKeyDown={(event) => event.key === "Escape" && onCancel()}
          placeholder={t("lists.notePlaceholder")}
          aria-label={t("lists.editNoteAria", { name: entry.domain })}
          maxLength={NOTE_MAX}
          autoComplete="off"
        />
        <button type="submit" className={`${styles.btn} ${styles.btnSm}`} disabled={busy}>
          {t("lists.noteSave")}
        </button>
        <button
          type="button"
          className={`${styles.btn} ${styles.btnSm} ${styles.btnGhost}`}
          onClick={onCancel}
          disabled={busy}
        >
          {t("lists.noteCancel")}
        </button>
      </div>
    </form>
  );
}

/** One rule card (allow or block): add field, removable rows, friendly empty
 *  state. Each row keeps its optional note, edited in place. */
function RuleCard({
  id,
  title,
  say,
  hint,
  accent,
  placeholder,
  entries,
  count,
  busy,
  onAdd,
  onRemove,
  onSetNote,
  onSetEnabled,
  scoped = [],
  scopedBusy,
  onRemoveScoped,
}: {
  id?: string;
  title: string;
  say: string;
  hint: string;
  accent: "allow" | "block";
  placeholder: string;
  entries: ListEntry[];
  count: number;
  busy: (domain: string) => boolean;
  onAdd: (domain: string, note: string | undefined) => Promise<boolean>;
  onRemove: (domain: string) => void;
  onSetNote: (domain: string, note: string) => void;
  onSetEnabled: (domain: string, enabled: boolean) => void;
  /** Freigaben einzelner Geräte/Gruppen, nur Anzeige + Entfernen. */
  scoped?: ScopedAllow[];
  scopedBusy?: (row: ScopedAllow) => boolean;
  onRemoveScoped?: (row: ScopedAllow) => void;
}) {
  const { t, locale } = useI18n();
  const [draft, setDraft] = useState("");
  const [noteDraft, setNoteDraft] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [invalid, setInvalid] = useState<"empty" | "shape" | null>(null);
  const [fresh, setFresh] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const errorId = `${accent}-rule-error`;

  async function submit(event: FormEvent) {
    event.preventDefault();
    const domain = draft.trim();
    if (!domain) {
      setInvalid("empty");
      inputRef.current?.focus();
      return;
    }
    if (!looksLikeDomain(domain)) {
      setInvalid("shape");
      inputRef.current?.focus();
      return;
    }
    const ok = await onAdd(domain, noteDraft.trim() || undefined);
    if (ok) {
      setFresh(domain.toLowerCase().replace(/^\*\./, ""));
      setDraft("");
      setNoteDraft("");
    }
  }

  return (
    <section
      id={id}
      className={styles.ruleCard}
      data-accent={accent}
      aria-labelledby={`${accent}-title`}
    >
      <div className={styles.ruleHead}>
        <h3 id={`${accent}-title`} className={styles.ruleTitle}>
          {title}
          <InfoHint label={title} text={hint} />
        </h3>
        <span
          className={styles.ruleCount}
          title={t("lists.ruleCountTitle", { n: entries.length.toLocaleString(locale) })}
        >
          {entries.length === 1
            ? t("lists.ruleCountOne")
            : t("lists.ruleCount", { n: entries.length.toLocaleString(locale) })}
        </span>
      </div>
      <p className={styles.ruleSay}>{say}</p>

      <WriteGuard>
        <form className={styles.ruleForm} onSubmit={submit} noValidate>
          <div className={styles.ruleFields}>
            <input
              ref={inputRef}
              className={styles.input}
              data-invalid={invalid ? true : undefined}
              aria-invalid={invalid ? true : undefined}
              aria-describedby={invalid ? errorId : undefined}
              value={draft}
              onChange={(event) => {
                setDraft(event.target.value);
                setInvalid(null);
              }}
              placeholder={placeholder}
              aria-label={t("lists.addDomainAria", { title })}
              autoComplete="off"
              spellCheck={false}
            />
            <button
              type="submit"
              className={`${styles.btn} ${accent === "block" ? styles.btnDanger : ""}`}
            >
              {accent === "allow" ? t("lists.allowAction") : t("lists.blockAction")}
            </button>
          </div>
          {invalid ? (
            <p id={errorId} className={styles.fieldError}>
              <Glyph name="alert" />
              {invalid === "empty" ? t("lists.ruleEmpty") : t("lists.ruleInvalid")}
            </p>
          ) : null}
          {draft.trim() ? (
            <input
              className={`${styles.input} ${styles.inputSm} ${styles.noteField}`}
              value={noteDraft}
              onChange={(event) => setNoteDraft(event.target.value)}
              placeholder={t("lists.notePlaceholder")}
              aria-label={t("lists.noteFieldAria", { title })}
              maxLength={NOTE_MAX}
              autoComplete="off"
            />
          ) : null}
        </form>

        {entries.length === 0 && scoped.length === 0 ? (
          <div className={styles.empty} data-compact>
            <EmptyArt />
            <h4 className={styles.emptyTitle}>
              {accent === "allow" ? t("lists.allowEmptyTitle") : t("lists.blockEmptyTitle")}
            </h4>
            <p className={styles.emptyText}>
              {accent === "allow" ? t("lists.allowEmptyText") : t("lists.blockEmptyText")}
            </p>
            {accent === "allow" ? (
              <Link to="/protokoll" className={`${styles.btn} ${styles.btnSm} ${styles.btnGhost}`}>
                {t("lists.toLog")}
              </Link>
            ) : null}
          </div>
        ) : (
          <ul className={styles.rules}>
            {entries.map((entry) =>
              editing === entry.domain ? (
                <li key={entry.domain} className={styles.rule}>
                  <NoteEditor
                    entry={entry}
                    busy={busy(entry.domain)}
                    onCancel={() => setEditing(null)}
                    onSave={(note) => {
                      onSetNote(entry.domain, note);
                      setEditing(null);
                    }}
                  />
                </li>
              ) : (
                <li
                  key={entry.domain}
                  className={styles.rule}
                  data-busy={busy(entry.domain) || undefined}
                  data-fresh={fresh === entry.domain || undefined}
                  data-off={!entry.enabled || undefined}
                >
                  <Toggle
                    label={t("lists.entryActiveAria", { name: entry.domain })}
                    checked={entry.enabled}
                    disabled={busy(entry.domain)}
                    onChange={(on) => onSetEnabled(entry.domain, on)}
                  />
                  <div className={styles.ruleMain}>
                    <span className={styles.ruleDomain}>{entry.domain}</span>
                    {entry.note ? <span className={styles.ruleNote}>{entry.note}</span> : null}
                    {!entry.enabled ? (
                      <span className={styles.ruleOff}>{t("lists.entryOffHint")}</span>
                    ) : null}
                    {entry.effective === false ? (
                      <span className={styles.ruleOff}>
                        {t("lists.entryNoEffect")}
                        <InfoHint label={entry.domain} text={t("lists.entryNoEffectHint")} />
                      </span>
                    ) : null}
                  </div>
                  <button
                    type="button"
                    className={styles.textButton}
                    aria-label={t(entry.note ? "lists.editNoteAria" : "lists.addNoteAria", {
                      name: entry.domain,
                    })}
                    onClick={() => setEditing(entry.domain)}
                  >
                    {t("lists.noteLabel")}
                  </button>
                  <button
                    type="button"
                    className={styles.iconButton}
                    aria-label={t("lists.removeAria", { name: entry.domain })}
                    title={t("common.remove")}
                    onClick={() => onRemove(entry.domain)}
                  >
                    <Glyph name="x" />
                  </button>
                </li>
              ),
            )}
          </ul>
        )}
        {entries.length > 0 ? (
          <p className={styles.ruleMerged}>
            {t(accent === "allow" ? "lists.allowMerged" : "lists.blockMerged", {
              n: count.toLocaleString(locale),
            })}
          </p>
        ) : null}
        {scoped.length > 0 ? (
          <div className={styles.scoped}>
            <h4 className={styles.scopedTitle}>{t("lists.scopedTitle")}</h4>
            <ul className={styles.rules}>
              {scoped.map((row) => (
                <li
                  key={`${row.scope}:${row.key}:${row.domain}`}
                  className={styles.rule}
                  data-busy={scopedBusy?.(row) || undefined}
                >
                  <div className={styles.ruleMain}>
                    <span className={styles.ruleDomain}>{row.domain}</span>
                    <span className={styles.ruleNote}>
                      {t(row.scope === "device" ? "lists.scopedDevice" : "lists.scopedGroup", {
                        name: row.label,
                      })}
                    </span>
                  </div>
                  <button
                    type="button"
                    className={styles.iconButton}
                    aria-label={t("lists.removeAria", { name: row.domain })}
                    title={t("common.remove")}
                    onClick={() => onRemoveScoped?.(row)}
                  >
                    <Glyph name="x" />
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </WriteGuard>
    </section>
  );
}

/** Freigabe, die nur für ein Gerät oder eine Gruppe gilt. */
interface ScopedAllow {
  domain: string;
  scope: "device" | "group";
  /** Ziel des Geräts bzw. Gruppen-Id. */
  key: string;
  label: string;
}

/** Geräte- und Gruppenfreigaben aus der Geräteansicht flachziehen. */
function scopedAllows(view: ClientsView): ScopedAllow[] {
  const rows: ScopedAllow[] = [];
  for (const client of view.clients) {
    if (!client.known) continue;
    for (const domain of client.policy?.allow ?? []) {
      rows.push({ domain, scope: "device", key: client.target, label: client.name ?? client.target });
    }
  }
  for (const group of view.groups) {
    for (const domain of group.policy?.allow ?? []) {
      rows.push({ domain, scope: "group", key: group.id, label: group.name });
    }
  }
  return rows.sort((a, b) => a.domain.localeCompare(b.domain) || a.label.localeCompare(b.label));
}

/** How often the per-list hit counts are re-read (server caches 60 s). */
const HITS_REFRESH_MS = 60_000;

/** Blocked lookups per list key over the last 24 h; null until loaded. */
function useListHits(): Map<string, number> | null {
  const [hits, setHits] = useState<Map<string, number> | null>(null);
  useEffect(() => {
    let controller = new AbortController();
    const load = () => {
      controller.abort();
      controller = new AbortController();
      api
        .listHits(controller.signal)
        .then((data) => setHits(new Map(data.lists.map((hit) => [hit.list, hit.count]))))
        .catch(() => {
          // Keep the last counts; the badge stays hidden until a read succeeds.
        });
    };
    load();
    const timer = setInterval(load, HITS_REFRESH_MS);
    return () => {
      clearInterval(timer);
      controller.abort();
    };
  }, []);
  return hits;
}

/** "x Treffer heute" for an active block list. Clickable → Protokoll with list filter. */
function HitsBadge({ count, listId }: { count: number; listId?: string }) {
  const { t, locale } = useI18n();
  const label =
    count === 1
      ? t("lists.hitsTodayOne")
      : t("lists.hitsToday", { n: count.toLocaleString(locale) });

  if (listId && count > 0) {
    return (
      <Link
        className={styles.hits}
        to={`/protokoll?list=${encodeURIComponent(listId)}`}
        title={t("lists.showInLog")}
      >
        {label}
      </Link>
    );
  }
  return (
    <span className={styles.hits} data-zero={count === 0 || undefined}>
      {label}
    </span>
  );
}

/** One card in the curated catalogue. */
function PresetCard({
  preset,
  sub,
  hits,
  pending,
  canEdit,
  onToggle,
  onSimulate,
}: {
  preset: Preset;
  sub?: Subscription;
  /** Blocked lookups today; undefined while unknown. */
  hits?: number;
  pending: boolean;
  canEdit: boolean;
  onToggle: (on: boolean) => void;
  onSimulate: () => void;
}) {
  const { t, lang } = useI18n();
  return (
    <article
      className={styles.preset}
      data-active={preset.active || undefined}
      data-recommended={preset.recommended || undefined}
    >
      <header className={styles.presetHead}>
        <div className={styles.presetTitleWrap}>
          <h4 className={styles.presetTitle}>{preset.name}</h4>
          <div className={styles.tags}>
            {preset.recommended ? (
              <span className={styles.badge} title={t("lists.recommendedHint")}>
                {t("lists.recommended")}
              </span>
            ) : null}
            {preset.kind !== "block" ? (
              <span className={styles.tag} data-kind={preset.kind}>
                {kindLabel(preset.kind, t)}
              </span>
            ) : null}
          </div>
        </div>
        <Toggle
          label={t("lists.activateAria", { name: preset.name })}
          checked={preset.active}
          disabled={pending || !canEdit}
          onChange={onToggle}
        />
      </header>

      <p className={styles.presetText}>{preset.description}</p>

      <div className={styles.risk}>
        <RiskMeter level={preset.fpLevel} />
        <p className={styles.riskText}>{preset.falsePositive}</p>
      </div>

      <div className={styles.presetFoot}>
        {preset.active && sub ? (
          <div className={styles.presetMeta}>
            <p className={styles.presetStatus}>{feedStatusText(sub, t, lang)}</p>
            {preset.kind === "block" && hits !== undefined ? <HitsBadge count={hits} listId={sub?.id} /> : null}
          </div>
        ) : (
          <span />
        )}
        {preset.kind === "block" ? (
          <button
            type="button"
            className={`${styles.btn} ${styles.btnSm} ${styles.btnGhost}`}
            onClick={onSimulate}
            title={t("lists.simulateHint")}
          >
            <Glyph name="flask" />
            {t("lists.simulate")}
          </button>
        ) : null}
      </div>
    </article>
  );
}

/** One subscribed feed as a row of the list card. */
function FeedRow({
  feed,
  pending,
  canEdit,
  fresh,
  hits,
  onToggle,
  onEdit,
  onRemove,
  onSimulate,
}: {
  feed: Subscription;
  pending: boolean;
  canEdit: boolean;
  fresh: boolean;
  /** Blocked lookups today; undefined while unknown. */
  hits?: number;
  onToggle: (on: boolean) => void;
  onEdit: () => void;
  onRemove: () => void;
  onSimulate: () => void;
}) {
  const { t, locale } = useI18n();
  const loading = feed.enabled && feed.lastFetchedMs === undefined && !feed.lastError;
  const ip = isIpList(feed);

  let stand: ReactNode;
  if (!feed.enabled) {
    stand = <span className={styles.standOff}>{t("lists.feedOff")}</span>;
  } else if (feed.lastError) {
    stand = (
      <span className={styles.standError}>
        <Glyph name="alert" />
        <span>{t("lists.feedFailed")}</span>
        {feed.lastError && (
          <span className={styles.standErrorDetail}>{feed.lastError}</span>
        )}
      </span>
    );
  } else if (loading) {
    stand = (
      <span className={styles.standLoading}>
        {t("lists.feedLoading")}
        <span className={styles.prog} aria-hidden="true">
          <i />
        </span>
      </span>
    );
  } else {
    stand = feed.lastFetchedMs !== undefined ? relativeTime(feed.lastFetchedMs, t) : "";
  }

  return (
    <li
      className={styles.row}
      data-off={!feed.enabled || undefined}
      data-error={feed.enabled && feed.lastError ? true : undefined}
      data-fresh={fresh || undefined}
    >
      <div className={styles.rowSwitch}>
        <Toggle
          label={t("lists.feedActiveAria", { name: feed.name })}
          checked={feed.enabled}
          disabled={pending || !canEdit}
          onChange={onToggle}
        />
      </div>
      <div className={styles.rowName}>
        <span className={styles.rowTitle}>
          <span className={styles.rowTitleText} title={feed.name}>
            {feed.name}
          </span>
          {feed.kind !== "block" ? (
            <span className={styles.tag} data-kind={feed.kind}>
              {kindLabel(feed.kind, t)}
            </span>
          ) : null}
          {feed.enabled && feed.kind === "block" && hits !== undefined ? (
            <HitsBadge count={hits} listId={feed.id} />
          ) : null}
        </span>
        <span className={styles.rowDesc} title={feed.url}>
          {feed.url}
        </span>
      </div>
      <div className={styles.rowCount}>
        {feed.lastCount !== undefined && !loading ? (
          <>
            {feed.lastCount.toLocaleString(locale)}
            <small>{ip ? t("lists.unitAddresses") : t("lists.unitDomains")}</small>
          </>
        ) : null}
      </div>
      <div className={styles.rowStand}>{stand}</div>
      <div className={styles.rowActions}>
        {feed.kind === "block" ? (
          <button
            type="button"
            className={`${styles.btn} ${styles.btnSm} ${styles.btnGhost}`}
            title={t("lists.simulateHint")}
            onClick={onSimulate}
          >
            <Glyph name="flask" />
            {t("lists.simulate")}
          </button>
        ) : null}
        <button
          type="button"
          className={styles.iconButton}
          aria-label={t("lists.editAria", { name: feed.name })}
          title={t("lists.editTitle")}
          disabled={pending || !canEdit}
          onClick={onEdit}
        >
          <Glyph name="pen" />
        </button>
        <button
          type="button"
          className={styles.iconButton}
          aria-label={t("lists.removeAria", { name: feed.name })}
          title={t("common.remove")}
          disabled={pending || !canEdit}
          onClick={onRemove}
        >
          <Glyph name="x" />
        </button>
      </div>
    </li>
  );
}

const PRESET_COLORS = [
  "#3b82f6", "#10b981", "#f59e0b", "#ef4444", "#8b5cf6",
  "#ec4899", "#06b6d4", "#84cc16", "#f97316", "#6366f1",
];

function defaultListName(id: string, t: T): string | null {
  if (id === "custom:default-allow") return t("lists.defaultAllowName");
  if (id === "custom:default-block") return t("lists.defaultBlockName");
  return null;
}

function CustomListCard({ list, pending, canEdit, onToggle, onEdit, onExport, onDelete }: {
  list: CustomListView; pending: boolean; canEdit: boolean;
  onToggle: (on: boolean) => void; onEdit: () => void; onExport: () => void; onDelete: () => void;
}) {
  const { t } = useI18n();
  const displayName = defaultListName(list.id, t) ?? list.name;
  const entryLabel = list.entryCount === 1
    ? t("lists.customEntriesOne")
    : t("lists.customEntries", { n: list.entryCount });
  return (
    <div className={styles.customCard} style={{ "--list-color": list.color } as CSSProperties} data-disabled={!list.enabled || undefined}>
      <div className={styles.customCardHead}>
        <span className={styles.customEmoji}>{list.emoji || "\uD83D\uDCCB"}</span>
        <div className={styles.customCardMeta}>
          <strong className={styles.customCardName}>{displayName}</strong>
          {list.description ? <span className={styles.customCardDesc}>{list.description}</span> : null}
        </div>
        <Toggle checked={list.enabled} onChange={onToggle} disabled={pending || !canEdit} label={displayName} />
      </div>
      <div className={styles.customCardBody}>
        <span className={styles.customCardKind}>{list.kind === "allow" ? t("lists.customKindAllow") : t("lists.customKindBlock")}</span>
        <span className={styles.customCardCount}>{entryLabel}</span>
        {list.sourceUrl ? <span className={styles.customCardSub} title={list.sourceUrl}>{t("lists.customSubscribed", { url: (() => { try { return new URL(list.sourceUrl).hostname; } catch { return list.sourceUrl; } })() })}</span> : null}
      </div>
      {canEdit ? (
        <div className={styles.customCardActions}>
          <button type="button" className={styles.btnGhost} data-size="sm" onClick={onEdit}>{t("lists.customEdit")}</button>
          <button type="button" className={styles.btnGhost} data-size="sm" onClick={onExport}><Glyph name="download" />{t("lists.customExport")}</button>
          <button type="button" className={`${styles.btnGhost} ${styles.btnDanger}`} data-size="sm" onClick={onDelete}>{t("lists.customDelete")}</button>
        </div>
      ) : null}
    </div>
  );
}

function CustomListEntriesModal({ list, open, onClose, onChanged, onOpenSettings }: {
  list: CustomListView | null; open: boolean; onClose: () => void;
  onChanged: (next: ListsView) => void; onOpenSettings: () => void;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState("");
  const [noteDraft, setNoteDraft] = useState("");
  const [invalid, setInvalid] = useState<"empty" | "shape" | null>(null);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => { if (open) { setDraft(""); setNoteDraft(""); setInvalid(null); setError(null); setEditing(null); } }, [open]);

  if (!list) return null;
  const displayName = defaultListName(list.id, t) ?? list.name;

  function markBusy(domain: string, on: boolean) {
    setBusy((prev) => { const next = new Set(prev); if (on) next.add(domain); else next.delete(domain); return next; });
  }

  async function run(domain: string, action: () => Promise<ListsView>) {
    markBusy(domain, true);
    setError(null);
    try { const next = await action(); onChanged(next); } catch (err) { setError(err instanceof ApiError ? err.message : t("common.saveFailed")); } finally { markBusy(domain, false); }
  }

  async function addEntry(event: FormEvent) {
    event.preventDefault();
    const domain = draft.trim();
    if (!domain) { setInvalid("empty"); inputRef.current?.focus(); return; }
    if (!looksLikeDomain(domain)) { setInvalid("shape"); inputRef.current?.focus(); return; }
    markBusy(domain, true);
    setError(null);
    try {
      const next = await api.addCustomListEntry(list!.id, domain, noteDraft.trim() || undefined);
      onChanged(next);
      setDraft(""); setNoteDraft("");
    } catch (err) { setError(err instanceof ApiError ? err.message : t("common.saveFailed")); } finally { markBusy(domain, false); }
  }

  return (
    <Modal open={open} onClose={onClose} title={`${displayName} — ${t("lists.customEditEntries")}`}>
      <div className={styles.clEntries}>
        {error ? <p className={styles.fieldError}><Glyph name="alert" />{error}</p> : null}

        <form className={styles.ruleForm} onSubmit={addEntry} noValidate>
          <div className={styles.ruleFields}>
            <input
              ref={inputRef}
              className={styles.input}
              data-invalid={invalid ? true : undefined}
              value={draft}
              onChange={(e) => { setDraft(e.target.value); setInvalid(null); }}
              placeholder={t("lists.customAddPlaceholder")}
              aria-label={t("lists.customAddEntry")}
              autoComplete="off" spellCheck={false}
            />
            <button type="submit" className={`${styles.btn} ${list.kind === "block" ? styles.btnDanger : ""}`}>
              {t("lists.customAddEntry")}
            </button>
          </div>
          {invalid ? <p className={styles.fieldError}><Glyph name="alert" />{invalid === "empty" ? t("lists.ruleEmpty") : t("lists.ruleInvalid")}</p> : null}
          {draft.trim() ? (
            <input className={`${styles.input} ${styles.inputSm} ${styles.noteField}`} value={noteDraft} onChange={(e) => setNoteDraft(e.target.value)} placeholder={t("lists.notePlaceholder")} autoComplete="off" maxLength={NOTE_MAX} />
          ) : null}
        </form>

        {list.entries.length === 0 ? (
          <div className={styles.empty} data-compact>
            <EmptyArt />
            <h4 className={styles.emptyTitle}>{t("lists.customNoEntries")}</h4>
            <p className={styles.emptyText}>{t("lists.customNoEntriesHint")}</p>
          </div>
        ) : (
          <ul className={styles.rules}>
            {list.entries.map((entry) =>
              editing === entry.domain ? (
                <li key={entry.domain} className={styles.rule}>
                  <NoteEditor entry={entry} busy={busy.has(entry.domain)} onCancel={() => setEditing(null)} onSave={(note) => { run(entry.domain, () => api.setCustomListEntryNote(list!.id, entry.domain, note)); setEditing(null); }} />
                </li>
              ) : (
                <li key={entry.domain} className={styles.rule} data-busy={busy.has(entry.domain) || undefined} data-off={!entry.enabled || undefined}>
                  <Toggle label={entry.domain} checked={entry.enabled} disabled={busy.has(entry.domain)} onChange={(on) => run(entry.domain, () => api.setCustomListEntryEnabled(list!.id, entry.domain, on))} />
                  <div className={styles.ruleMain}>
                    <span className={styles.ruleDomain}>{entry.domain}</span>
                    {entry.note ? <span className={styles.ruleNote}>{entry.note}</span> : null}
                    {!entry.enabled ? <span className={styles.ruleOff}>{t("lists.entryOffHint")}</span> : null}
                  </div>
                  <button type="button" className={styles.textButton} onClick={() => setEditing(entry.domain)}>{t("lists.noteLabel")}</button>
                  <button type="button" className={styles.iconButton} aria-label={t("lists.removeAria", { name: entry.domain })} title={t("common.remove")} onClick={() => run(entry.domain, () => api.removeCustomListEntry(list!.id, entry.domain))}><Glyph name="x" /></button>
                </li>
              ),
            )}
          </ul>
        )}

        <div className={styles.clEntriesBar}>
          <button type="button" className={`${styles.btn} ${styles.btnGhost} ${styles.btnSm}`} onClick={onOpenSettings}>
            <Glyph name="pen" />{t("lists.customSettings")}
          </button>
        </div>
      </div>
    </Modal>
  );
}

function CreateCustomListModal({ open, editing, onClose, onSubmit }: {
  open: boolean; editing: CustomListView | null; onClose: () => void;
  onSubmit: (data: { name: string; kind: ListKind; description: string; author: string; color: string; emoji: string }) => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(editing?.name ?? "");
  const [kind, setKind] = useState<ListKind>(editing?.kind ?? "block");
  const [description, setDescription] = useState(editing?.description ?? "");
  const [author, setAuthor] = useState(editing?.author ?? "");
  const [color, setColor] = useState(editing?.color ?? PRESET_COLORS[0]);
  const [emoji, setEmoji] = useState(editing?.emoji ?? "");
  const [nameError, setNameError] = useState(false);
  useEffect(() => {
    if (editing) { setName(editing.name); setKind(editing.kind); setDescription(editing.description); setAuthor(editing.author); setColor(editing.color); setEmoji(editing.emoji); }
    else { setName(""); setKind("block"); setDescription(""); setAuthor(""); setColor(PRESET_COLORS[Math.floor(Math.random() * PRESET_COLORS.length)]); setEmoji(""); }
    setNameError(false);
  }, [editing, open]);
  function submit(e: FormEvent) {
    e.preventDefault();
    if (!name.trim()) { setNameError(true); return; }
    onSubmit({ name: name.trim(), kind, description: description.trim(), author: author.trim(), color, emoji: emoji.trim() });
  }
  return (
    <Modal open={open} onClose={onClose} title={editing ? t("lists.customEdit") : t("lists.customNew")}>
      <form onSubmit={submit} noValidate>
        <div className={styles.composerFields}>
          <label className={styles.fieldLabel}>{t("lists.customName")}
            <input className={styles.input} data-invalid={nameError || undefined} value={name} onChange={(e) => { setName(e.target.value); setNameError(false); }} placeholder={t("lists.customNamePlaceholder")} autoFocus autoComplete="off" />
          </label>
          {nameError ? <p className={styles.fieldError}><Glyph name="alert" />{t("lists.customNameEmpty")}</p> : null}
          {!editing ? (
            <div className={styles.seg} role="radiogroup" aria-label={t("lists.customKind")}>
              {(["block", "allow"] as ListKind[]).map((k) => (
                <button key={k} type="button" role="radio" aria-checked={kind === k} className={styles.segButton} onClick={() => setKind(k)}>
                  {k === "allow" ? t("lists.customKindAllow") : t("lists.customKindBlock")}
                </button>
              ))}
            </div>
          ) : null}
          <label className={styles.fieldLabel}>{t("lists.customDescription")}
            <input className={styles.input} value={description} onChange={(e) => setDescription(e.target.value)} placeholder={t("lists.customDescriptionPlaceholder")} autoComplete="off" />
          </label>
          <label className={styles.fieldLabel}>{t("lists.customAuthor")}
            <input className={styles.input} value={author} onChange={(e) => setAuthor(e.target.value)} placeholder={t("lists.customAuthorPlaceholder")} autoComplete="off" />
          </label>
          <div className={styles.customColorRow}>
            <label className={styles.fieldLabel}>{t("lists.customColor")}
              <div className={styles.colorPicker}>
                {PRESET_COLORS.map((c) => (
                  <button key={c} type="button" className={styles.colorDot} data-selected={color === c || undefined} style={{ background: c }} onClick={() => setColor(c)} aria-label={c} />
                ))}
              </div>
            </label>
            <label className={styles.fieldLabel}>{t("lists.customEmoji")}
              <input className={`${styles.input} ${styles.emojiInput}`} value={emoji} onChange={(e) => setEmoji(e.target.value)} placeholder={t("lists.customEmojiPlaceholder")} autoComplete="off" maxLength={4} />
            </label>
          </div>
        </div>
        <div className={styles.composerBar}>
          <div />
          <div className={styles.composerButtons}>
            <button type="button" className={`${styles.btn} ${styles.btnGhost}`} onClick={onClose}>{t("lists.noteCancel")}</button>
            <button type="submit" className={styles.btn}>{editing ? t("lists.customUpdate") : t("lists.customCreate")}</button>
          </div>
        </div>
      </form>
    </Modal>
  );
}

/** Which part of the lists area this page shows: "mine" holds URL feeds plus
 *  the own allow/block rules, "presets" the curated catalogue. */
export type ListsSection = "mine" | "presets";

export function Lists({ section }: { section: ListsSection }) {
  const { t, locale } = useI18n();
  const { canEdit } = useAuth();
  const [view, setView] = useState<ListsView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [refreshing, setRefreshing] = useState(false);
  const [presetFilter, setPresetFilter] = useState<string>("all");
  const [searchParams, setSearchParams] = useSearchParams();
  const focus = searchParams.get("focus");
  const [simTarget, setSimTarget] = useState<{
    kind: "preset" | "subscription";
    key: string;
    name: string;
  } | null>(null);

  // Custom list modal state.
  const [clModalOpen, setClModalOpen] = useState(false);
  const [clEditing, setClEditing] = useState<CustomListView | null>(null);
  const [clEntriesFor, setClEntriesFor] = useState<CustomListView | null>(null);
  const [migrationDismissed, setMigrationDismissed] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  // Composer for a hand-added subscription.
  const [composing, setComposing] = useState(searchParams.get("add") === "1");
  const [feedName, setFeedName] = useState("");
  const [feedUrl, setFeedUrl] = useState("");
  const [feedKind, setFeedKind] = useState<ListKind>("block");
  const [urlInvalid, setUrlInvalid] = useState<"empty" | "shape" | null>(null);
  const [nameInvalid, setNameInvalid] = useState(false);
  const [freshFeed, setFreshFeed] = useState<string | null>(null);
  const [editingFeed, setEditingFeed] = useState<Subscription | null>(null);
  const [editName, setEditName] = useState("");
  const [editUrl, setEditUrl] = useState("");
  const [editKind, setEditKind] = useState<ListKind>("block");
  const [editUrlInvalid, setEditUrlInvalid] = useState<"empty" | "shape" | null>(null);
  const [editNameInvalid, setEditNameInvalid] = useState(false);
  const urlRef = useRef<HTMLInputElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const addRef = useRef<HTMLButtonElement>(null);
  const hits = useListHits();
  const [scoped, setScoped] = useState<ScopedAllow[]>([]);


  // Geräte- und Gruppenfreigaben, damit sie hier sichtbar und entfernbar sind.
  function loadScoped(signal?: AbortSignal) {
    api
      .clients(signal)
      .then((clients) => setScoped(scopedAllows(clients)))
      .catch(() => {
        // Ohne Geräteansicht bleibt nur die globale Liste sichtbar.
      });
  }
  useEffect(() => {
    if (section !== "mine") return;
    const controller = new AbortController();
    loadScoped(controller.signal);
    return () => controller.abort();
  }, [section]);

  async function removeScoped(row: ScopedAllow) {
    const key = `scoped:${row.scope}:${row.key}:${row.domain}`;
    mark(key, true);
    setError(null);
    try {
      await api.removeScopedAllow(row.scope, row.key, row.domain);
      setScoped((prev) => prev.filter((r) => r !== row));
    } catch (err) {
      setError(t(errorKey(err)));
      loadScoped();
    } finally {
      mark(key, false);
    }
  }

  useEffect(() => {
    const controller = new AbortController();
    api
      .lists(controller.signal)
      .then(setView)
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(t("lists.loadFailed"));
      });
    return () => controller.abort();
  }, [t]);

  // Freshly activated feeds download in the background; re-pull until resolved.
  usePendingFeedPoll(view?.subscriptions ?? null, setView);

  // "Liste hinzufügen" from the presets page lands here with ?add=1.
  const addParam = searchParams.get("add");
  useEffect(() => {
    if (section === "mine" && addParam === "1" && canEdit) setComposing(true);
  }, [section, addParam, canEdit]);

  // Deep-link from the query log: scroll to the rule behind a block and pulse it.
  useEffect(() => {
    if (!view || !focus) return;
    let targetId: string | null = null;
    if (section === "mine" && focus === "allow") {
      targetId = "list-allow";
    } else if (section === "presets" && focus === "threatip") {
      setPresetFilter("threatip");
      targetId = "preset-cards";
    }
    if (!targetId) return;
    const el = document.getElementById(targetId);
    if (!el) return;
    el.scrollIntoView({ behavior: "smooth", block: "center" });
    el.classList.add(styles.focusPulse);
    const timer = setTimeout(() => el.classList.remove(styles.focusPulse), 2200);
    return () => clearTimeout(timer);
  }, [view, focus, section]);

  useEffect(() => {
    if (composing) urlRef.current?.focus();
  }, [composing]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 4000);
    return () => clearTimeout(timer);
  }, [notice]);

  function mark(key: string, on: boolean) {
    setPending((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }

  /** Run a mutation, replace the view with its result, surface any error. */
  async function run(key: string, action: () => Promise<ListsView>): Promise<ListsView | null> {
    mark(key, true);
    setError(null);
    try {
      const next = await action();
      setView(next);
      return next;
    } catch (err) {
      setError(t(errorKey(err)));
      return null;
    } finally {
      mark(key, false);
    }
  }

  async function refreshAll() {
    setRefreshing(true);
    setError(null);
    setNotice(null);
    try {
      const response = await api.refreshLists();
      setView(response.lists);
      const failed = response.outcomes.filter((outcome) => outcome.error).length;
      if (failed > 0) {
        setError(t("lists.someRefreshFailed", { n: failed }));
      } else {
        setNotice(t("lists.refreshDone"));
      }
    } catch {
      setError(t("lists.refreshFailed"));
    } finally {
      setRefreshing(false);
    }
  }

  async function createOrUpdateCustomList(data: { name: string; kind: ListKind; description: string; author: string; color: string; emoji: string }) {
    if (clEditing) {
      const next = await run(`cl:${clEditing.id}`, () => api.updateCustomList(clEditing.id, data.name, data.description, data.author, data.color, data.emoji));
      if (next) { setClModalOpen(false); setClEditing(null); }
    } else {
      const next = await run("cl:create", () => api.createCustomList(data.name, data.kind, data.description, data.author, data.color, data.emoji));
      if (next) { setClModalOpen(false); }
    }
  }

  async function deleteCustomList(list: CustomListView) {
    if (!window.confirm(t("lists.customDeleteConfirm", { name: list.name }))) return;
    await run(`cl:${list.id}`, () => api.deleteCustomList(list.id));
  }

  async function exportCustomList(list: CustomListView) {
    try {
      const file = await api.exportCustomList(list.id);
      const blob = new Blob([JSON.stringify(file, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `${list.name.replace(/[^a-zA-Z0-9_-]/g, "_")}.justlist`;
      a.click();
      URL.revokeObjectURL(url);
      setNotice(t("lists.customExported"));
    } catch (err) {
      setError(t(errorKey(err)));
    }
  }

  async function importCustomListFile(file: File) {
    try {
      const text = await file.text();
      const parsed: JustListFile = JSON.parse(text);
      const next = await run("cl:import", () => api.importCustomList(parsed));
      if (next) setNotice(t("lists.customImported", { name: parsed.name }));
    } catch (err) {
      setError(t(errorKey(err)));
    }
  }

  function closeComposer() {
    setComposing(false);
    if (searchParams.has("add")) {
      const next = new URLSearchParams(searchParams);
      next.delete("add");
      setSearchParams(next, { replace: true });
    }
    setUrlInvalid(null);
    setNameInvalid(false);
    setFeedName("");
    setFeedUrl("");
    setFeedKind("block");
    requestAnimationFrame(() => addRef.current?.focus());
  }

  async function addFeed(event: FormEvent) {
    event.preventDefault();
    const url = feedUrl.trim();
    const name = feedName.trim();
    if (!url) {
      setUrlInvalid("empty");
      urlRef.current?.focus();
      return;
    }
    if (!looksLikeListUrl(url)) {
      setUrlInvalid("shape");
      urlRef.current?.focus();
      return;
    }
    if (!name) {
      setNameInvalid(true);
      nameRef.current?.focus();
      return;
    }
    const before = new Set(view?.subscriptions.map((sub) => sub.id) ?? []);
    const next = await run("add-feed", () => api.addSubscription(name, url, feedKind));
    if (next) {
      const added = next.subscriptions.find((sub) => !before.has(sub.id));
      setFreshFeed(added?.id ?? null);
      closeComposer();
    }
  }

  function openEdit(feed: Subscription) {
    setEditingFeed(feed);
    // Name leer lassen, wenn nur die URL als Platzhalter-Name gespeichert ist
    setEditName(feed.name === feed.url ? "" : feed.name);
    setEditUrl(feed.url);
    setEditKind(feed.kind as ListKind);
    setEditUrlInvalid(null);
    setEditNameInvalid(false);
  }

  function closeEdit() {
    setEditingFeed(null);
  }

  async function saveEdit(event: FormEvent) {
    event.preventDefault();
    if (!editingFeed) return;
    const url = editUrl.trim();
    const name = editName.trim();
    if (!url) {
      setEditUrlInvalid("empty");
      return;
    }
    if (!looksLikeListUrl(url)) {
      setEditUrlInvalid("shape");
      return;
    }
    if (!name) {
      setEditNameInvalid(true);
      return;
    }
    const next = await run(`feed:${editingFeed.id}`, () =>
      api.updateSubscription(editingFeed.id, name, url, editKind),
    );
    if (next) closeEdit();
  }

  const head = (title: string, sentence: ReactNode, actions: ReactNode) => (
    <header className={styles.head}>
      <div className={styles.headText}>
        <h1 className={styles.title}>{title}</h1>
        {sentence ? <p className={styles.say}>{sentence}</p> : null}
      </div>
      {actions ? <div className={styles.headActions}>{actions}</div> : null}
    </header>
  );

  const pageTitle = section === "mine" ? t("nav.lists") : t("lists.presetsTitle");

  if (!view) {
    return (
      <div className={styles.page}>
        {head(pageTitle, null, null)}
        {error ? (
          <p className={styles.banner} role="alert">
            <Glyph name="alert" />
            {error}
          </p>
        ) : (
          <div className={styles.card} aria-busy="true">
            {[0, 1, 2].map((index) => (
              <div key={index} className={styles.skeletonRow}>
                <span />
                <span />
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }

  // NRD warn feeds belong to the phishing page.
  const blockingSubs = view.subscriptions.filter((sub) => sub.kind !== "warn");
  const feeds = blockingSubs.filter((sub) => !sub.preset);
  const activeSubs = blockingSubs.filter((sub) => sub.enabled);
  // blockActive is the server's total of active blocked domains, feeds included.
  const domainsBlocked = view.blockActive;
  const addressesBlocked = activeSubs
    .filter((sub) => sub.kind === "blockip")
    .reduce((sum, sub) => sum + (sub.lastCount ?? 0), 0);
  const lastFetched = activeSubs.reduce<number | undefined>(
    (max, sub) =>
      sub.lastFetchedMs !== undefined && (max === undefined || sub.lastFetchedMs > max)
        ? sub.lastFetchedMs
        : max,
    undefined,
  );

  const catalogPresets = view.presets.filter((preset) => preset.kind !== "warn");
  const activePresets = catalogPresets.filter((preset) => preset.active).length;

  const fmt = (n: number) => n.toLocaleString(locale);
  const refreshSentence =
    lastFetched !== undefined
      ? t("lists.summaryRefresh", { hours: REFRESH_HOURS, time: relativeTime(lastFetched, t, true).replace(/\.$/, "") })
      : t("lists.summaryRefreshNever", { hours: REFRESH_HOURS });

  const activeCount = activeSubs.length;
  const sentenceMine = rich(
    [
      activeCount === 1
        ? t("lists.summaryListsOne", { n: bold(fmt(activeCount)) })
        : t("lists.summaryLists", { n: bold(fmt(activeCount)) }),
      addressesBlocked > 0
        ? t("lists.summaryBlockedIp", {
            domains: bold(fmt(domainsBlocked)),
            ips: bold(fmt(addressesBlocked)),
          })
        : t("lists.summaryBlocked", { domains: bold(fmt(domainsBlocked)) }),
    ].join(", ") +
      ". " +
      refreshSentence,
  );
  const sentencePresets = rich(
    t("lists.presetsSummary", {
      on: bold(fmt(activePresets)),
      total: bold(fmt(catalogPresets.length)),
    }) +
      " " +
      refreshSentence,
  );

  const refreshButton = (
    <button
      type="button"
      className={`${styles.btn} ${styles.btnGhost}`}
      data-busy={refreshing || undefined}
      onClick={refreshAll}
      disabled={refreshing || !canEdit}
    >
      {refreshing ? null : <Glyph name="refresh" />}
      {refreshing ? t("lists.refreshing") : t("lists.refreshNow")}
    </button>
  );
  const addButton =
    section === "mine" ? (
      <button
        ref={addRef}
        type="button"
        className={styles.btn}
        onClick={() => (composing ? closeComposer() : setComposing(true))}
        aria-expanded={composing}
        aria-controls="feed-composer"
        disabled={!canEdit}
      >
        <Glyph name="plus" />
        {t("lists.addList")}
      </button>
    ) : canEdit ? (
      <Link to="/listen/url?add=1" className={styles.btn}>
        <Glyph name="plus" />
        {t("lists.addList")}
      </Link>
    ) : null;

  const messages = (
    <>
      {error ? (
        <p className={styles.banner} role="alert">
          <Glyph name="alert" />
          {error}
        </p>
      ) : null}
      <p className={styles.notice} role="status" hidden={!notice}>
        {notice}
      </p>
    </>
  );

  // Composer chips: recommended presets that are still off.
  const suggestions = catalogPresets
    .filter((preset) => !preset.active && preset.recommended && preset.kind !== "allow")
    .sort((a, b) => presetRank(a) - presetRank(b))
    .slice(0, 5);

  if (section === "mine") {
    return (
      <div className={styles.page}>
        {head(
          pageTitle,
          sentenceMine,
          <>
            {refreshButton}
            {addButton}
          </>,
        )}
        {messages}

        <section className={styles.section} aria-labelledby="feeds-title">
          <div className={styles.sectionHead}>
            <h2 id="feeds-title" className={styles.sectionTitle}>
              {t("lists.feedsTitle")}
            </h2>
            <p className={styles.sectionLead}>{t("lists.feedsLead")}</p>
          </div>

          <div className={styles.card}>
            {feeds.length === 0 && !composing ? (
              <div className={styles.empty}>
                <EmptyArt />
                <h3 className={styles.emptyTitle}>{t("lists.feedsEmptyTitle")}</h3>
                <p className={styles.emptyText}>{t("lists.feedsEmptyText")}</p>
                <div className={styles.emptyActions}>
                  {canEdit ? (
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnSm}`}
                      onClick={() => setComposing(true)}
                    >
                      <Glyph name="plus" />
                      {t("lists.addList")}
                    </button>
                  ) : null}
                  <Link
                    to="/listen/fertige"
                    className={`${styles.btn} ${styles.btnSm} ${styles.btnGhost}`}
                  >
                    {t("lists.toPresets")}
                  </Link>
                </div>
              </div>
            ) : feeds.length === 0 ? null : (
              <ul className={styles.rows}>
                {feeds.map((feed) => (
                  <FeedRow
                    key={feed.id}
                    feed={feed}
                    pending={pending.has(`feed:${feed.id}`)}
                    canEdit={canEdit}
                    fresh={freshFeed === feed.id}
                    hits={hits ? (hits.get(feed.id) ?? 0) : undefined}
                    onToggle={(on) =>
                      run(`feed:${feed.id}`, () => api.setSubscriptionEnabled(feed.id, on))
                    }
                    onEdit={() => openEdit(feed)}
                    onRemove={() => run(`feed:${feed.id}`, () => api.removeSubscription(feed.id))}
                    onSimulate={() =>
                      setSimTarget({ kind: "subscription", key: feed.id, name: feed.name })
                    }
                  />
                ))}
              </ul>
            )}

            {editingFeed ? (
              <Modal open onClose={closeEdit} title={t("lists.editTitle")}>
                <form onSubmit={saveEdit} noValidate>
                  <div className={styles.composerFields}>
                    <input
                      className={`${styles.input} ${styles.urlInput}`}
                      data-invalid={editUrlInvalid ? true : undefined}
                      aria-invalid={editUrlInvalid ? true : undefined}
                      type="url"
                      inputMode="url"
                      value={editUrl}
                      onChange={(e) => { setEditUrl(e.target.value); setEditUrlInvalid(null); }}
                      placeholder={t("lists.feedUrlPlaceholder")}
                      aria-label={t("lists.feedUrlAria")}
                      autoComplete="off"
                      spellCheck={false}
                    />
                    <input
                      className={`${styles.input} ${styles.nameInput}`}
                      data-invalid={editNameInvalid ? true : undefined}
                      aria-invalid={editNameInvalid ? true : undefined}
                      required
                      aria-required="true"
                      value={editName}
                      onChange={(e) => { setEditName(e.target.value); setEditNameInvalid(false); }}
                      placeholder={t("lists.feedNamePlaceholder")}
                      aria-label={t("lists.feedNameAria")}
                      autoComplete="off"
                    />
                  </div>
                  {editUrlInvalid ? (
                    <p className={styles.fieldError}>
                      <Glyph name="alert" />
                      {editUrlInvalid === "empty" ? t("lists.feedUrlEmpty") : t("lists.feedUrlInvalid")}
                    </p>
                  ) : null}
                  {editNameInvalid ? (
                    <p className={styles.fieldError}>
                      <Glyph name="alert" />
                      {t("lists.feedNameEmpty")}
                    </p>
                  ) : null}
                  <div className={styles.composerBar}>
                    <div className={styles.seg} role="radiogroup" aria-label={t("lists.feedKindAria")}>
                      {(["block", "allow", "blockip"] as ListKind[]).map((kind) => (
                        <button
                          key={kind}
                          type="button"
                          role="radio"
                          aria-checked={editKind === kind}
                          className={styles.segButton}
                          onClick={() => setEditKind(kind)}
                        >
                          {kindLabel(kind, t)}
                        </button>
                      ))}
                    </div>
                    <div className={styles.composerButtons}>
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnGhost}`}
                        onClick={closeEdit}
                      >
                        {t("lists.noteCancel")}
                      </button>
                      <button
                        type="submit"
                        className={styles.btn}
                        data-busy={pending.has(`feed:${editingFeed.id}`) || undefined}
                        disabled={pending.has(`feed:${editingFeed.id}`)}
                      >
                        {t("lists.editSave")}
                      </button>
                    </div>
                  </div>
                </form>
              </Modal>
            ) : null}

            {composing ? (
              <WriteGuard>
                <div id="feed-composer" className={styles.composer}>
                  <form className={styles.composerForm} onSubmit={addFeed} noValidate>
                    <div className={styles.composerFields}>
                      <input
                        ref={urlRef}
                        className={`${styles.input} ${styles.urlInput}`}
                        data-invalid={urlInvalid ? true : undefined}
                        aria-invalid={urlInvalid ? true : undefined}
                        aria-describedby={urlInvalid ? "feed-url-error" : undefined}
                        type="url"
                        inputMode="url"
                        value={feedUrl}
                        onChange={(event) => {
                          setFeedUrl(event.target.value);
                          setUrlInvalid(null);
                        }}
                        onKeyDown={(event) => event.key === "Escape" && closeComposer()}
                        placeholder={t("lists.feedUrlPlaceholder")}
                        aria-label={t("lists.feedUrlAria")}
                        autoComplete="off"
                        spellCheck={false}
                      />
                      <input
                        ref={nameRef}
                        className={`${styles.input} ${styles.nameInput}`}
                        data-invalid={nameInvalid ? true : undefined}
                        aria-invalid={nameInvalid ? true : undefined}
                        aria-describedby={nameInvalid ? "feed-name-error" : undefined}
                        required
                        aria-required="true"
                        value={feedName}
                        onChange={(event) => {
                          setFeedName(event.target.value);
                          setNameInvalid(false);
                        }}
                        onKeyDown={(event) => event.key === "Escape" && closeComposer()}
                        placeholder={t("lists.feedNamePlaceholder")}
                        aria-label={t("lists.feedNameAria")}
                        autoComplete="off"
                      />
                    </div>
                    {urlInvalid ? (
                      <p id="feed-url-error" className={styles.fieldError}>
                        <Glyph name="alert" />
                        {urlInvalid === "empty" ? t("lists.feedUrlEmpty") : t("lists.feedUrlInvalid")}
                      </p>
                    ) : null}
                    {nameInvalid ? (
                      <p id="feed-name-error" className={styles.fieldError}>
                        <Glyph name="alert" />
                        {t("lists.feedNameEmpty")}
                      </p>
                    ) : null}
                    <div className={styles.composerBar}>
                      <div className={styles.seg} role="radiogroup" aria-label={t("lists.feedKindAria")}>
                        {(["block", "allow", "blockip"] as ListKind[]).map((kind) => (
                          <button
                            key={kind}
                            type="button"
                            role="radio"
                            aria-checked={feedKind === kind}
                            className={styles.segButton}
                            onClick={() => setFeedKind(kind)}
                          >
                            {kindLabel(kind, t)}
                          </button>
                        ))}
                      </div>
                      <div className={styles.composerButtons}>
                        <button
                          type="button"
                          className={`${styles.btn} ${styles.btnGhost}`}
                          onClick={closeComposer}
                        >
                          {t("lists.noteCancel")}
                        </button>
                        <button
                          type="submit"
                          className={styles.btn}
                          data-busy={pending.has("add-feed") || undefined}
                          disabled={pending.has("add-feed")}
                        >
                          {t("lists.subscribe")}
                        </button>
                      </div>
                    </div>
                  </form>
                  {suggestions.length > 0 ? (
                    <div className={styles.chips}>
                      <span className={styles.chipsLabel}>{t("lists.suggestionsLabel")}</span>
                      {suggestions.map((preset) => (
                        <button
                          key={preset.key}
                          type="button"
                          className={styles.chip}
                          disabled={pending.has(`preset:${preset.key}`)}
                          title={preset.description}
                          onClick={async () => {
                            const next = await run(`preset:${preset.key}`, () =>
                              api.setPreset(preset.key, true),
                            );
                            if (next) {
                              setNotice(t("lists.presetOn", { name: preset.name }));
                            }
                          }}
                        >
                          <Glyph name="plus" />
                          {preset.name}
                        </button>
                      ))}
                      <Link to="/listen/fertige" className={styles.chipLink}>
                        {t("lists.allPresets")}
                        <Glyph name="arrow" />
                      </Link>
                    </div>
                  ) : null}
                </div>
              </WriteGuard>
            ) : null}
          </div>

          {activePresets > 0 ? (
            <p className={styles.aside}>
              {rich(t(activePresets === 1 ? "lists.presetsActiveNoteOne" : "lists.presetsActiveNote", { n: bold(fmt(activePresets)) }))}{" "}
              <Link to="/listen/fertige" className={styles.inlineLink}>
                {t("lists.managePresets")}
                <Glyph name="arrow" />
              </Link>
            </p>
          ) : null}
        </section>

        {view.showMigrationNotice && !migrationDismissed ? (
          <div className={styles.migrationBanner} role="status">
            <Glyph name="info" />
            <p>
              {t("lists.migrationNotice", {
                allow: (() => { const cl = view.customLists.find((c) => c.kind === "allow"); return cl ? (defaultListName(cl.id, t) ?? cl.name) : "?"; })(),
                block: (() => { const cl = view.customLists.find((c) => c.kind === "block"); return cl ? (defaultListName(cl.id, t) ?? cl.name) : "?"; })(),
              })}
            </p>
            <button type="button" className={`${styles.btn} ${styles.btnSm}`} onClick={() => { setMigrationDismissed(true); api.dismissMigrationNotice().catch(() => {}); }}>
              {t("lists.migrationDismiss")}
            </button>
          </div>
        ) : null}

        <section className={styles.section} aria-labelledby="custom-title">
          <div className={styles.sectionHead}>
            <h2 id="custom-title" className={styles.sectionTitle}>{t("lists.customTitle")}</h2>
            <p className={styles.sectionLead}>{t("lists.customLead")}</p>
          </div>
          <div className={styles.customActions}>
            {canEdit ? (
              <>
                <button type="button" className={styles.btn} onClick={() => { setClEditing(null); setClModalOpen(true); }}>
                  <Glyph name="plus" />{t("lists.customNew")}
                </button>
                <button type="button" className={`${styles.btn} ${styles.btnGhost}`} onClick={() => fileInputRef.current?.click()}>
                  <Glyph name="upload" />{t("lists.customImport")}
                </button>
                <input ref={fileInputRef} type="file" accept=".justlist,application/json" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) void importCustomListFile(f); e.target.value = ""; }} />
              </>
            ) : null}
          </div>
          {view.customLists.length === 0 ? (
            <div className={styles.card}>
              <div className={styles.empty}>
                <EmptyArt />
                <h3 className={styles.emptyTitle}>{t("lists.customEmpty")}</h3>
                <p className={styles.emptyText}>{t("lists.customEmptyHint")}</p>
              </div>
            </div>
          ) : (
            <div className={styles.customGrid}>
              {view.customLists.map((cl) => (
                <CustomListCard
                  key={cl.id}
                  list={cl}
                  pending={pending.has(`cl:${cl.id}`)}
                  canEdit={canEdit}
                  onToggle={(on) => run(`cl:${cl.id}`, () => api.setCustomListEnabled(cl.id, on))}
                  onEdit={() => setClEntriesFor(cl)}
                  onExport={() => void exportCustomList(cl)}
                  onDelete={() => void deleteCustomList(cl)}
                />
              ))}
            </div>
          )}
        </section>

        <CustomListEntriesModal
          list={clEntriesFor ? (view.customLists.find((cl) => cl.id === clEntriesFor.id) ?? clEntriesFor) : null}
          open={clEntriesFor !== null}
          onClose={() => setClEntriesFor(null)}
          onChanged={setView}
          onOpenSettings={() => { setClEditing(clEntriesFor); setClModalOpen(true); setClEntriesFor(null); }}
        />
        <CreateCustomListModal open={clModalOpen} editing={clEditing} onClose={() => { setClModalOpen(false); setClEditing(null); }} onSubmit={createOrUpdateCustomList} />

        <section className={styles.section} aria-labelledby="rules-title">
          <div className={styles.sectionHead}>
            <h2 id="rules-title" className={styles.sectionTitle}>
              {t("lists.rulesTitle")}
            </h2>
            <p className={styles.sectionLead}>{t("lists.lead")}</p>
          </div>
          <div className={styles.ruleGrid}>
            <RuleCard
              id="list-allow"
              title={t("lists.allowShort")}
              say={t("lists.allowSay")}
              hint={t("lists.allowHint")}
              accent="allow"
              placeholder={t("lists.allowPlaceholder")}
              entries={view.allow}
              count={view.allowActive}
              busy={(domain) => pending.has(`allow:${domain}`)}
              onAdd={async (domain, note) =>
                (await run(`allow:${domain}`, () => api.addAllow(domain, note))) !== null
              }
              onRemove={(domain) => run(`allow:${domain}`, () => api.removeAllow(domain))}
              onSetNote={(domain, note) =>
                run(`allow:${domain}`, () => api.setAllowNote(domain, note))
              }
              onSetEnabled={(domain, enabled) =>
                run(`allow:${domain}`, () => api.setAllowEnabled(domain, enabled))
              }
              scoped={scoped}
              scopedBusy={(row) => pending.has(`scoped:${row.scope}:${row.key}:${row.domain}`)}
              onRemoveScoped={(row) => void removeScoped(row)}
            />
            <RuleCard
              title={t("lists.blockShort")}
              say={t("lists.blockSay")}
              hint={t("lists.blockHint")}
              accent="block"
              placeholder={t("lists.blockPlaceholder")}
              entries={view.block}
              count={view.blockActive}
              busy={(domain) => pending.has(`block:${domain}`)}
              onAdd={async (domain, note) =>
                (await run(`block:${domain}`, () => api.addBlock(domain, note))) !== null
              }
              onRemove={(domain) => run(`block:${domain}`, () => api.removeBlock(domain))}
              onSetNote={(domain, note) =>
                run(`block:${domain}`, () => api.setBlockNote(domain, note))
              }
              onSetEnabled={(domain, enabled) =>
                run(`block:${domain}`, () => api.setBlockEnabled(domain, enabled))
              }
            />
          </div>
        </section>

        <SimulateModal target={simTarget} onClose={() => setSimTarget(null)} />
      </div>
    );
  }

  // Presets: filter chips plus cards grouped by category.
  const categoryCounts = catalogPresets.reduce<Record<string, number>>((acc, preset) => {
    acc[preset.category] = (acc[preset.category] ?? 0) + 1;
    return acc;
  }, {});
  const filterChips = [
    { key: "all", label: t("lists.filterAll"), count: catalogPresets.length },
    ...CATEGORY_ORDER.filter((category) => categoryCounts[category]).map((category) => ({
      key: category,
      label: t(`category.${category}` as MessageKey),
      count: categoryCounts[category],
    })),
  ];
  const orderedPresets = [...catalogPresets].sort((a, b) => presetRank(a) - presetRank(b));
  const knownCategories = new Set<string>(CATEGORY_ORDER);
  const groups = [
    ...CATEGORY_ORDER.map((category) => ({
      key: category as string,
      label: t(`category.${category}` as MessageKey),
      presets: orderedPresets.filter((preset) => preset.category === category),
    })),
    {
      key: "other",
      label: t("lists.categoryOther"),
      presets: orderedPresets.filter((preset) => !knownCategories.has(preset.category)),
    },
  ].filter(
    (group) =>
      group.presets.length > 0 && (presetFilter === "all" || presetFilter === group.key),
  );

  return (
    <div className={styles.page}>
      {head(
        pageTitle,
        sentencePresets,
        <>
          {refreshButton}
          {addButton}
        </>,
      )}
      {messages}

      <div className={styles.tools}>
        <div className={styles.seg} role="group" aria-label={t("lists.filterAria")}>
          {filterChips.map((chip) => (
            <button
              key={chip.key}
              type="button"
              aria-pressed={presetFilter === chip.key}
              className={styles.segButton}
              onClick={() => setPresetFilter(chip.key)}
            >
              {chip.label}
              <span className={styles.segCount}>{chip.count}</span>
            </button>
          ))}
        </div>
        <p className={styles.toolsLead}>{t("lists.presetsLead")}</p>
      </div>

      <div id="preset-cards" className={styles.groups}>
        {groups.map((group) => {
          const on = group.presets.filter((preset) => preset.active).length;
          return (
            <section key={group.key} className={styles.group} aria-labelledby={`group-${group.key}`}>
              <div className={styles.groupHead}>
                <h3 id={`group-${group.key}`} className={styles.groupTitle}>
                  {group.label}
                </h3>
                <span className={styles.groupCount}>
                  {t("lists.groupActive", { on: fmt(on), n: fmt(group.presets.length) })}
                </span>
              </div>
              <div className={styles.presetGrid}>
                {group.presets.map((preset) => {
                  const sub = view.subscriptions.find((item) => item.preset === preset.key);
                  return (
                    <PresetCard
                      key={preset.key}
                      preset={preset}
                      sub={sub}
                      hits={hits && sub ? (hits.get(sub.id) ?? 0) : undefined}
                      pending={pending.has(`preset:${preset.key}`)}
                      canEdit={canEdit}
                      onToggle={(on) =>
                        run(`preset:${preset.key}`, () => api.setPreset(preset.key, on))
                      }
                      onSimulate={() =>
                        setSimTarget({ kind: "preset", key: preset.key, name: preset.name })
                      }
                    />
                  );
                })}
              </div>
            </section>
          );
        })}
      </div>

      <SimulateModal target={simTarget} onClose={() => setSimTarget(null)} />
    </div>
  );
}

/** Dry-run dialog: measures a list against the recorded log, never activates it. */
function SimulateModal({
  target,
  onClose,
}: {
  target: { kind: "preset" | "subscription"; key: string; name: string } | null;
  onClose: () => void;
}) {
  const { t, lang } = useI18n();
  const locale = lang === "de" ? "de-DE" : "en-US";
  const [windowHours, setWindowHours] = useState(24);
  const [result, setResult] = useState<SimulateResult | null>(null);
  const [state, setState] = useState<"idle" | "loading" | "error">("idle");

  useEffect(() => {
    if (!target) {
      setResult(null);
      setState("idle");
      return;
    }
    let active = true;
    setState("loading");
    setResult(null);
    api
      .simulateList(target.kind, target.key, windowHours)
      .then((data) => {
        if (!active) return;
        setResult(data);
        setState("idle");
      })
      .catch(() => {
        if (!active) return;
        setState("error");
      });
    return () => {
      active = false;
    };
  }, [target, windowHours]);

  if (!target) return null;

  const fmt = (n: number) => n.toLocaleString(locale);

  return (
    <Modal open onClose={onClose} title={t("lists.simulateTitle", { name: target.name })}>
      <div className={styles.sim}>
        <p className={styles.simLead}>{t("lists.simulateLead")}</p>

        <div className={styles.seg} role="group" aria-label={t("lists.simulateWindow")}>
          {[24, 168].map((hours) => (
            <button
              key={hours}
              type="button"
              aria-pressed={windowHours === hours}
              className={styles.segButton}
              onClick={() => setWindowHours(hours)}
            >
              {hours === 24 ? t("lists.simulateDay") : t("lists.simulateWeek")}
            </button>
          ))}
        </div>

        {state === "loading" && (
          <p className={styles.simInfo}>
            <span className={styles.spinner} aria-hidden="true" />
            {t("lists.simulateRunning")}
          </p>
        )}
        {state === "error" && <p className={styles.fieldError}>{t("lists.simulateFailed")}</p>}

        {state === "idle" && result && (
          result.scannedQueries === 0 ? (
            <p className={styles.simInfo}>{t("lists.simulateNoData")}</p>
          ) : (
            <div className={styles.simResult}>
              <p className={styles.simHeadline}>
                {t("lists.simulateHeadline", {
                  queries: fmt(result.wouldBlockQueries),
                  domains: fmt(result.affectedDomains),
                  devices: fmt(result.affectedDevices),
                })}
              </p>
              <p className={styles.simMeta}>
                {t("lists.simulateMeta", {
                  rules: fmt(result.ruleCount),
                  scanned: fmt(result.scannedQueries),
                })}
                {result.truncated ? ` ${t("lists.simulateTruncated")}` : ""}
              </p>

              {result.collateral.length > 0 && (
                <div className={styles.simCollateral}>
                  <h3 className={styles.simSubtitle}>{t("lists.simulateCollateral")}</h3>
                  <ul className={styles.simDomains}>
                    {result.collateral.map((d) => (
                      <li key={d.name}>
                        <span className={styles.simDomainName}>{d.name}</span>
                        <span className={styles.simDomainCount}>{fmt(d.count)}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {result.perDevice.length > 0 && (
                <div className={styles.simBlock}>
                  <h3 className={styles.simSubtitle}>{t("lists.simulatePerDevice")}</h3>
                  <ul className={styles.simBars}>
                    {result.perDevice.map((device) => (
                      <li key={device.client} className={styles.simBar}>
                        <span className={styles.simBarLabel}>{device.name ?? device.client}</span>
                        <span className={styles.simBarTrack}>
                          <span
                            className={styles.simBarFill}
                            style={{
                              transform: `scaleX(${Math.max(
                                0.04,
                                device.queries / result.perDevice[0].queries,
                              )})`,
                            }}
                          />
                        </span>
                        <span className={styles.simBarValue}>{fmt(device.queries)}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {result.topDomains.length > 0 && (
                <div className={styles.simBlock}>
                  <h3 className={styles.simSubtitle}>{t("lists.simulateTopDomains")}</h3>
                  <ul className={styles.simDomains}>
                    {result.topDomains.map((d) => (
                      <li key={d.name}>
                        <span className={styles.simDomainName}>{d.name}</span>
                        <span className={styles.simDomainCount}>{fmt(d.count)}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )
        )}
      </div>
    </Modal>
  );
}

/** Status for a preset card from its feed's last-fetch fields. */
function feedStatusText(
  feed: { kind?: string; lastError?: string; lastCount?: number; lastFetchedMs?: number },
  t: T,
  lang: Lang,
  locale: string = lang === "de" ? "de-DE" : "en-US",
): ReactNode {
  if (feed.lastError) {
    return (
      <span className={styles.standError} title={feed.lastError}>
        <Glyph name="alert" />
        {t("lists.feedFailed")}
      </span>
    );
  }
  if (feed.lastCount !== undefined && feed.lastFetchedMs !== undefined) {
    const count = feed.lastCount.toLocaleString(locale);
    const time = relativeTime(feed.lastFetchedMs, t);
    return (
      <span className={styles.statusOk}>
        {feed.kind === "blockip"
          ? t("lists.feedCountIp", { count, time })
          : t("lists.feedCount", { count, time })}
      </span>
    );
  }
  return <span className={styles.standLoading}>{t("lists.feedLoading")}</span>;
}
