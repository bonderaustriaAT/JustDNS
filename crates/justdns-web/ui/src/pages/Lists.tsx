import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { NavLink, useSearchParams } from "react-router-dom";

import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import { useAuth } from "../state/auth";
import {
  ApiError,
  api,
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
function relativeTime(ms: number, t: T): string {
  const diff = Date.now() - ms;
  if (diff < 60_000) return t("time.justUpdated");
  const minutes = Math.round(diff / 60_000);
  if (minutes < 60) return t("time.minutesAgo", { n: minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t("time.hoursAgo", { n: hours });
  const days = Math.round(hours / 24);
  return days === 1 ? t("time.oneDayAgo") : t("time.daysAgo", { n: days });
}

/** The catalogue categories in the order the filter shows them. */
const CATEGORY_ORDER: Preset["category"][] = [
  "ads",
  "security",
  "threatip",
  "privacy",
  "bypass",
  "allow",
];

/** Catalogue sort rank: the JustDNS list leads, then the other recommended
 *  picks, then the long tail. Lower sorts first; equal ranks keep their original
 *  order (Array.prototype.sort is stable), so within each band the curated
 *  gentle-to-aggressive order is preserved. */
function presetRank(preset: Preset): number {
  if (preset.key === "justdns-dach") return 0;
  if (preset.recommended) return 1;
  return 2;
}

/** A five-pip meter for a list's false-positive risk: how much legitimate
 *  traffic it might catch by mistake. The subject here is risk, so it reads as
 *  a scale, not a badge. */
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

/** The inline note form a row turns into when its note is edited, so editing
 *  happens in place rather than in a separate panel. Seeded from the current
 *  note; an empty value clears it. */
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
      <span className={styles.entryName}>{entry.domain}</span>
      <input
        ref={inputRef}
        className={styles.noteInput}
        value={note}
        onChange={(event) => setNote(event.target.value)}
        onKeyDown={(event) => event.key === "Escape" && onCancel()}
        placeholder={t("lists.notePlaceholder")}
        aria-label={t("lists.editNoteAria", { name: entry.domain })}
        maxLength={NOTE_MAX}
        autoComplete="off"
      />
      <button type="submit" className={styles.noteSave} disabled={busy}>
        {t("lists.noteSave")}
      </button>
      <button type="button" className={styles.noteCancel} onClick={onCancel} disabled={busy}>
        {t("lists.noteCancel")}
      </button>
    </form>
  );
}

/** An editor for one manual list: an add field over a list of removable rows.
 *  Deliberately not a free-text box — each entry is its own row with its own
 *  remove control, so the list stays legible and a single typo can't wipe it.
 *  Each entry can carry an optional note, shown under the name and edited in
 *  place; the add field has its own optional note input beside the domain. */
function EntryEditor({
  id,
  title,
  hint,
  accent,
  placeholder,
  entries,
  count,
  busy,
  onAdd,
  onRemove,
  onSetNote,
}: {
  id?: string;
  title: string;
  hint: string;
  accent: "allow" | "block";
  placeholder: string;
  entries: ListEntry[];
  count: number;
  busy: (domain: string) => boolean;
  onAdd: (domain: string, note: string | undefined) => void;
  onRemove: (domain: string) => void;
  onSetNote: (domain: string, note: string) => void;
}) {
  const { t, locale } = useI18n();
  const [draft, setDraft] = useState("");
  const [noteDraft, setNoteDraft] = useState("");
  const [editing, setEditing] = useState<string | null>(null);

  function submit(event: FormEvent) {
    event.preventDefault();
    const domain = draft.trim();
    if (!domain) return;
    onAdd(domain, noteDraft.trim() || undefined);
    setDraft("");
    setNoteDraft("");
  }

  return (
    <section
      id={id}
      className={styles.editor}
      data-accent={accent}
      aria-labelledby={`${accent}-title`}
    >
      <div className={styles.editorHead}>
        <h3 id={`${accent}-title`} className={styles.editorTitle}>
          {title}
          <InfoHint label={title} text={hint} />
        </h3>
        <span className={styles.editorCount}>
          {t("lists.countActive", {
            count: count.toLocaleString(locale),
            noun: t("lists.countNoun"),
          })}
        </span>
      </div>

      <form className={styles.addRow} onSubmit={submit}>
        <input
          className={styles.input}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          placeholder={placeholder}
          aria-label={t("lists.addDomainAria", { title })}
          autoComplete="off"
          spellCheck={false}
        />
        <input
          className={styles.noteField}
          value={noteDraft}
          onChange={(event) => setNoteDraft(event.target.value)}
          placeholder={t("lists.notePlaceholder")}
          aria-label={t("lists.noteFieldAria", { title })}
          maxLength={NOTE_MAX}
          autoComplete="off"
        />
        <button type="submit" className={styles.addButton}>
          {t("common.add")}
        </button>
      </form>

      {entries.length === 0 ? (
        <p className={styles.empty}>{t("lists.noOwnEntries")}</p>
      ) : (
        <ul className={styles.entries}>
          {entries.map((entry) =>
            editing === entry.domain ? (
              <li key={entry.domain} className={styles.entry}>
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
              <li key={entry.domain} className={styles.entry}>
                <div className={styles.entryMain}>
                  <span className={styles.entryName}>{entry.domain}</span>
                  {entry.note ? <span className={styles.entryNote}>{entry.note}</span> : null}
                </div>
                <div className={styles.entryActions}>
                  <button
                    type="button"
                    className={styles.noteButton}
                    aria-label={t(entry.note ? "lists.editNoteAria" : "lists.addNoteAria", {
                      name: entry.domain,
                    })}
                    onClick={() => setEditing(entry.domain)}
                  >
                    {t("lists.noteLabel")}
                  </button>
                  <button
                    type="button"
                    className={styles.remove}
                    aria-label={t("lists.removeAria", { name: entry.domain })}
                    title={t("common.remove")}
                    onClick={() => onRemove(entry.domain)}
                  >
                    ✕
                  </button>
                </div>
              </li>
            ),
          )}
        </ul>
      )}
    </section>
  );
}

/** One card in the curated catalogue, with its description, risk meter, live
 *  status and the one-click toggle. */
function PresetCard({
  preset,
  sub,
  pending,
  canEdit,
  onToggle,
  onSimulate,
}: {
  preset: Preset;
  sub?: Subscription;
  pending: boolean;
  canEdit: boolean;
  onToggle: (on: boolean) => void;
  onSimulate: () => void;
}) {
  const { t, lang } = useI18n();
  return (
    <article
      className={styles.card}
      data-active={preset.active || undefined}
      data-recommended={preset.recommended || undefined}
    >
      <header className={styles.cardHead}>
        <div className={styles.cardTitleWrap}>
          <h3 className={styles.cardTitle}>{preset.name}</h3>
          <div className={styles.cardTags}>
            {preset.recommended && (
              <span className={styles.recommendedTag} title={t("lists.recommendedHint")}>
                {t("lists.recommended")}
              </span>
            )}
            <span className={styles.kind} data-kind={preset.kind}>
              {preset.kind === "allow"
                ? t("lists.kindAllow")
                : preset.kind === "blockip"
                  ? t("lists.kindBlockIp")
                  : t("lists.kindBlock")}
            </span>
            <span className={styles.categoryTag}>
              {t(`category.${preset.category}` as MessageKey)}
            </span>
          </div>
        </div>
        <Toggle
          label={t("lists.activateAria", { name: preset.name })}
          checked={preset.active}
          disabled={pending || !canEdit}
          onChange={onToggle}
        />
      </header>

      <p className={styles.cardText}>{preset.description}</p>

      <div className={styles.risk}>
        <RiskMeter level={preset.fpLevel} />
        <p className={styles.riskText}>{preset.falsePositive}</p>
      </div>

      <div className={styles.cardFoot}>
        {preset.active && sub ? (
          <p className={styles.status}>{feedStatusText(sub, t, lang)}</p>
        ) : (
          <span />
        )}
        {preset.kind === "block" && (
          <button
            type="button"
            className={styles.simButton}
            onClick={onSimulate}
            title={t("lists.simulateHint")}
          >
            {t("lists.simulate")}
          </button>
        )}
      </div>
    </article>
  );
}

/** Which part of the Block/Allow area this page shows. The header nav splits it
 *  so no one page runs long: "mine" holds the user's own entries (manual
 *  allow/block plus URL subscriptions), "presets" the curated catalogue. */
export type ListsSection = "mine" | "presets";

export function Lists({ section }: { section: ListsSection }) {
  const { t, lang, locale } = useI18n();
  const { canEdit } = useAuth();
  const [view, setView] = useState<ListsView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [refreshing, setRefreshing] = useState(false);
  const [presetFilter, setPresetFilter] = useState<string>("all");
  const [searchParams] = useSearchParams();
  const focus = searchParams.get("focus");
  // The list currently open in the dry-run dialog, or null when it is closed.
  const [simTarget, setSimTarget] = useState<{
    kind: "preset" | "subscription";
    key: string;
    name: string;
  } | null>(null);

  // Hand-added subscription form.
  const [feedName, setFeedName] = useState("");
  const [feedUrl, setFeedUrl] = useState("");
  const [feedKind, setFeedKind] = useState<ListKind>("block");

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

  // A freshly activated feed downloads in the background, so the view above
  // still shows it as "loading…". Re-pull the view while that is the case, so
  // the row resolves to a count or an error on its own.
  usePendingFeedPoll(view?.subscriptions ?? null, setView);

  // A deep-link from the query log's decision trace carries a `focus` so the page
  // opens on the rule behind a block: the allow editor for a name block, the
  // threat-IP presets for a response-IP block. Scroll it into view and pulse it
  // once the list has loaded (so the target is in the DOM).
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

  function mark(key: string, on: boolean) {
    setPending((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }

  /** Run a mutation, replace the view with its result, surface any error. */
  async function run(key: string, action: () => Promise<ListsView>) {
    mark(key, true);
    setError(null);
    try {
      setView(await action());
    } catch (err) {
      setError(t(errorKey(err)));
    } finally {
      mark(key, false);
    }
  }

  async function refreshAll() {
    setRefreshing(true);
    setError(null);
    try {
      const response = await api.refreshLists();
      setView(response.lists);
      const failed = response.outcomes.filter((outcome) => outcome.error).length;
      if (failed > 0) {
        setError(t("lists.someRefreshFailed", { n: failed }));
      }
    } catch {
      setError(t("lists.refreshFailed"));
    } finally {
      setRefreshing(false);
    }
  }

  function addFeed(event: FormEvent) {
    event.preventDefault();
    const url = feedUrl.trim();
    if (!url) return;
    run(`add-feed`, () => api.addSubscription(feedName.trim(), url, feedKind)).then(() => {
      setFeedName("");
      setFeedUrl("");
    });
  }

  if (!view) {
    return (
      <div className={styles.page}>
        <h1 className={styles.title}>{t("nav.blockAllow")}</h1>
        <p className={styles.lead}>{error ?? t("common.loading")}</p>
      </div>
    );
  }

  const feeds = view.subscriptions.filter((sub) => !sub.preset);

  // The NRD warn feeds are managed on the Phishing-Schutz page, not here, so they
  // never appear in the block/allow catalogue.
  const catalogPresets = view.presets.filter((preset) => preset.kind !== "warn");
  // Build the filter chips from the categories actually present, each with its
  // count, so the bar mirrors the catalogue. "Alle" always leads.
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
  // Recommended lists lead the catalogue, the JustDNS list always first, so a new
  // user meets the sensible picks (and our own) before the long tail.
  const orderedPresets = [...catalogPresets].sort((a, b) => presetRank(a) - presetRank(b));
  const visiblePresets =
    presetFilter === "all"
      ? orderedPresets
      : orderedPresets.filter((preset) => preset.category === presetFilter);

  return (
    <div className={styles.page}>
      <div className={styles.header}>
        <div>
          <h1 className={styles.title}>{t("nav.blockAllow")}</h1>
          {section === "mine" ? <p className={styles.lead}>{t("lists.lead")}</p> : null}
        </div>
        <button
          type="button"
          className={styles.refresh}
          onClick={refreshAll}
          disabled={refreshing || !canEdit}
        >
          {refreshing ? t("lists.refreshing") : t("lists.refreshAll")}
        </button>
      </div>

      {/* On phones the header's Block/Allow menu is replaced by the bottom tab
          bar, so the two sub-pages get an in-page switch of their own here. */}
      <nav className={styles.subnav} aria-label={t("nav.blockAllow")}>
        <NavLink
          to="/listen/url"
          className={({ isActive }) => (isActive ? styles.subnavActive : styles.subnavLink)}
        >
          {t("nav.listsUrl")}
        </NavLink>
        <NavLink
          to="/listen/fertige"
          className={({ isActive }) => (isActive ? styles.subnavActive : styles.subnavLink)}
        >
          {t("nav.listsPresets")}
        </NavLink>
      </nav>

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {section === "mine" ? (
      <WriteGuard>
      <div className={styles.editors}>
        <EntryEditor
          id="list-allow"
          title={t("lists.allowTitle")}
          hint={t("lists.allowHint")}
          accent="allow"
          placeholder={t("lists.allowPlaceholder")}
          entries={view.allow}
          count={view.allowActive}
          busy={(domain) => pending.has(`allow:${domain}`)}
          onAdd={(domain, note) => run(`allow:${domain}`, () => api.addAllow(domain, note))}
          onRemove={(domain) => run(`allow:${domain}`, () => api.removeAllow(domain))}
          onSetNote={(domain, note) => run(`allow:${domain}`, () => api.setAllowNote(domain, note))}
        />
        <EntryEditor
          title={t("lists.blockTitle")}
          hint={t("lists.blockHint")}
          accent="block"
          placeholder={t("lists.blockPlaceholder")}
          entries={view.block}
          count={view.blockActive}
          busy={(domain) => pending.has(`block:${domain}`)}
          onAdd={(domain, note) => run(`block:${domain}`, () => api.addBlock(domain, note))}
          onRemove={(domain) => run(`block:${domain}`, () => api.removeBlock(domain))}
          onSetNote={(domain, note) => run(`block:${domain}`, () => api.setBlockNote(domain, note))}
        />
      </div>
      </WriteGuard>
      ) : null}

      {section === "presets" ? (
      <section className={styles.section} aria-labelledby="presets-title">
        <div className={styles.sectionHead}>
          <h2 id="presets-title" className={styles.sectionTitle}>
            {t("lists.presetsTitle")}
          </h2>
          <p className={styles.sectionLead}>{t("lists.presetsLead")}</p>
        </div>

        <div className={styles.filters} role="tablist" aria-label={t("lists.filterAria")}>
          {filterChips.map((chip) => (
            <button
              key={chip.key}
              type="button"
              role="tab"
              aria-selected={presetFilter === chip.key}
              className={styles.filter}
              data-active={presetFilter === chip.key || undefined}
              onClick={() => setPresetFilter(chip.key)}
            >
              {chip.label}
              <span className={styles.filterCount}>{chip.count}</span>
            </button>
          ))}
        </div>

        <div id="preset-cards" className={styles.cards}>
          {visiblePresets.map((preset) => (
            <PresetCard
              key={preset.key}
              preset={preset}
              sub={view.subscriptions.find((sub) => sub.preset === preset.key)}
              pending={pending.has(`preset:${preset.key}`)}
              canEdit={canEdit}
              onToggle={(on) =>
                run(`preset:${preset.key}`, () => api.setPreset(preset.key, on))
              }
              onSimulate={() =>
                setSimTarget({ kind: "preset", key: preset.key, name: preset.name })
              }
            />
          ))}
        </div>
      </section>
      ) : null}

      {section === "mine" ? (
      <section className={styles.section} aria-labelledby="feeds-title">
        <div className={styles.sectionHead}>
          <h2 id="feeds-title" className={styles.sectionTitle}>
            {t("lists.feedsTitle")}
          </h2>
          <p className={styles.sectionLead}>{t("lists.feedsLead")}</p>
        </div>

        <WriteGuard>
        <form className={styles.feedForm} onSubmit={addFeed}>
          <input
            className={styles.input}
            value={feedName}
            onChange={(event) => setFeedName(event.target.value)}
            placeholder={t("lists.feedNamePlaceholder")}
            aria-label={t("lists.feedNameAria")}
            autoComplete="off"
          />
          <input
            className={styles.input}
            value={feedUrl}
            onChange={(event) => setFeedUrl(event.target.value)}
            placeholder={t("lists.feedUrlPlaceholder")}
            aria-label={t("lists.feedUrlAria")}
            autoComplete="off"
            spellCheck={false}
          />
          <select
            className={styles.select}
            value={feedKind}
            onChange={(event) => setFeedKind(event.target.value as ListKind)}
            aria-label={t("lists.feedKindAria")}
          >
            <option value="block">{t("lists.kindBlock")}</option>
            <option value="allow">{t("lists.kindAllow")}</option>
            <option value="blockip">{t("lists.kindBlockIp")}</option>
          </select>
          <button type="submit" className={styles.addButton} disabled={pending.has("add-feed")}>
            {t("lists.subscribe")}
          </button>
        </form>
        </WriteGuard>

        {feeds.length === 0 ? (
          <p className={styles.empty}>{t("lists.noFeeds")}</p>
        ) : (
          <ul className={styles.feeds}>
            {feeds.map((feed) => (
              <li key={feed.id} className={styles.feed} data-off={!feed.enabled || undefined}>
                <div className={styles.feedMain}>
                  <span className={styles.feedName}>{feed.name}</span>
                  <span className={styles.feedUrl}>{feed.url}</span>
                  <span className={styles.feedStatus}>
                    <span className={styles.kind} data-kind={feed.kind}>
                      {feed.kind === "allow"
                        ? t("lists.kindAllow")
                        : feed.kind === "blockip"
                          ? t("lists.kindBlockIp")
                          : t("lists.kindBlock")}
                    </span>
                    {feedStatusText(feed, t, lang, locale)}
                  </span>
                </div>
                <div className={styles.feedActions}>
                  <Toggle
                    label={t("lists.feedActiveAria", { name: feed.name })}
                    checked={feed.enabled}
                    disabled={pending.has(`feed:${feed.id}`) || !canEdit}
                    onChange={(on) =>
                      run(`feed:${feed.id}`, () => api.setSubscriptionEnabled(feed.id, on))
                    }
                  />
                  {feed.kind === "block" && (
                    <button
                      type="button"
                      className={styles.simButton}
                      title={t("lists.simulateHint")}
                      onClick={() =>
                        setSimTarget({ kind: "subscription", key: feed.id, name: feed.name })
                      }
                    >
                      {t("lists.simulate")}
                    </button>
                  )}
                  <button
                    type="button"
                    className={styles.remove}
                    aria-label={t("lists.removeAria", { name: feed.name })}
                    title={t("common.remove")}
                    disabled={pending.has(`feed:${feed.id}`) || !canEdit}
                    onClick={() => run(`feed:${feed.id}`, () => api.removeSubscription(feed.id))}
                  >
                    ✕
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>
      ) : null}

      <SimulateModal target={simTarget} onClose={() => setSimTarget(null)} />
    </div>
  );
}

/** The dry-run dialog: measures the chosen list against the recorded query log
 *  over a day or a week and shows what it would newly block, by device and by
 *  domain, plus any explicitly-allowed names it would catch. Runs when opened
 *  and whenever the window changes; never activates the list. */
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

  // Re-run when the target or the window changes. A stale request from a closed
  // or switched dialog is dropped via the abort flag.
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

        <div className={styles.simWindow} role="tablist" aria-label={t("lists.simulateWindow")}>
          <button
            type="button"
            role="tab"
            aria-selected={windowHours === 24}
            className={styles.simWindowButton}
            data-active={windowHours === 24 || undefined}
            onClick={() => setWindowHours(24)}
          >
            {t("lists.simulateDay")}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={windowHours === 168}
            className={styles.simWindowButton}
            data-active={windowHours === 168 || undefined}
            onClick={() => setWindowHours(168)}
          >
            {t("lists.simulateWeek")}
          </button>
        </div>

        {state === "loading" && <p className={styles.simInfo}>{t("lists.simulateRunning")}</p>}
        {state === "error" && <p className={styles.statusError}>{t("lists.simulateFailed")}</p>}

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
                              width: `${Math.max(
                                4,
                                Math.round(
                                  (device.queries / result.perDevice[0].queries) * 100,
                                ),
                              )}%`,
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

/** Human-readable status for a feed row from its last-fetch fields. Number
 *  formatting follows the given locale; the relative time follows `lang`. */
function feedStatusText(
  feed: { kind?: string; lastError?: string; lastCount?: number; lastFetchedMs?: number },
  t: T,
  lang: Lang,
  locale: string = lang === "de" ? "de-DE" : "en-US",
): ReactNode {
  if (feed.lastError) {
    return <span className={styles.statusError}>{t("lists.feedFailed")}</span>;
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
  return <span className={styles.statusPending}>{t("lists.feedLoading")}</span>;
}
