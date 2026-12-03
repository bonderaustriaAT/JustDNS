import {
  cloneElement,
  isValidElement,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import {
  api,
  apiErrorText,
  type HomeEntry,
  type HomeEntryStatus,
  type HomePortal,
  type HomeSection,
  type HomeSuggestion,
  type HomeSymbol,
  type HomeView,
} from "../lib/api";
import {
  entryCount,
  HOME_LIMITS,
  hostOf,
  linkOf,
  localId,
  noteHomeAvailable,
  portalUrl,
  PORTAL_DOMAIN,
  cleanLabel,
  hostLabel,
  smartIcon,
  titleFromUrl,
  toWire,
  useHomeStatus,
  useHomeSymbols,
  useJustHomeAvailable,
  useUserList,
  validatePortal,
  type EntryField,
  type PortalProblems,
} from "../lib/home";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { HomeIconView, StatusDot, UI } from "./HomeIcon";
import { HomeIconPicker, iconLabel } from "./HomeIconPicker";
import {
  AccessChoice,
  colorFor,
  CopyButton,
  entriesFromSuggestions,
  UserPicker,
} from "./JustHome";
import styles from "./JustHome.module.css";

type DragItem =
  | { kind: "entry"; id: string }
  | { kind: "section"; id: string }
  | { kind: "suggestion"; item: HomeSuggestion }
  | { kind: "link" }
  | { kind: "newSection" };

type EntryDrop = { section: string; index: number };

type Confirm =
  | { kind: "portal" }
  | { kind: "section"; id: string }
  | { kind: "leave"; to: string }
  | null;

type Translate = (key: MessageKey, vars?: Record<string, string | number>) => string;

// --- Pure portal edits ---

function locate(portal: HomePortal, entryId: string): { si: number; ei: number } | null {
  for (let si = 0; si < portal.sections.length; si += 1) {
    const ei = portal.sections[si].entries.findIndex((entry) => entry.id === entryId);
    if (ei >= 0) return { si, ei };
  }
  return null;
}

function withSections(portal: HomePortal, sections: HomeSection[]): HomePortal {
  return { ...portal, sections };
}

function insertEntry(portal: HomePortal, sectionId: string, index: number, entry: HomeEntry) {
  return withSections(
    portal,
    portal.sections.map((section) => {
      if (section.id !== sectionId) return section;
      const entries = [...section.entries];
      entries.splice(Math.max(0, Math.min(index, entries.length)), 0, entry);
      return { ...section, entries };
    }),
  );
}

function removeEntry(portal: HomePortal, entryId: string) {
  return withSections(
    portal,
    portal.sections.map((section) => ({
      ...section,
      entries: section.entries.filter((entry) => entry.id !== entryId),
    })),
  );
}

function moveEntry(portal: HomePortal, entryId: string, sectionId: string, index: number) {
  const from = locate(portal, entryId);
  if (!from) return portal;
  const entry = portal.sections[from.si].entries[from.ei];
  let target = index;
  if (portal.sections[from.si].id === sectionId && from.ei < index) target -= 1;
  return insertEntry(removeEntry(portal, entryId), sectionId, target, entry);
}

function patchEntry(portal: HomePortal, entryId: string, patch: Partial<HomeEntry>) {
  return withSections(
    portal,
    portal.sections.map((section) => ({
      ...section,
      entries: section.entries.map((entry) =>
        entry.id === entryId ? { ...entry, ...patch } : entry,
      ),
    })),
  );
}

function moveSection(portal: HomePortal, sectionId: string, index: number) {
  const from = portal.sections.findIndex((section) => section.id === sectionId);
  if (from < 0) return portal;
  const sections = [...portal.sections];
  const [section] = sections.splice(from, 1);
  const target = from < index ? index - 1 : index;
  sections.splice(Math.max(0, Math.min(target, sections.length)), 0, section);
  return withSections(portal, sections);
}

function stateLabel(t: Translate, status: HomeEntryStatus | undefined): string {
  if (!status || status.state === "unknown") return t("home.state.unknown");
  if (status.state === "down") return t("home.state.down");
  return status.latencyMs !== undefined
    ? t("home.state.upMs", { ms: Math.round(status.latencyMs) })
    : t("home.state.up");
}

export function JustHomeBuilder() {
  const { id = "" } = useParams();
  const { t } = useI18n();
  const navigate = useNavigate();
  const { isAdmin, isPrimary } = useAuth();
  const canWrite = isAdmin && isPrimary;
  const known = useJustHomeAvailable();
  const symbols = useHomeSymbols();
  const status = useHomeStatus();

  const [view, setView] = useState<HomeView | null>(null);
  const [draft, setDraft] = useState<HomePortal | null>(null);
  const [saved, setSaved] = useState("");
  const [notFound, setNotFound] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [suggestions, setSuggestions] = useState<HomeSuggestion[]>([]);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [panel, setPanel] = useState<"entry" | "portal">("portal");
  const [picker, setPicker] = useState(false);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [showProblems, setShowProblems] = useState(false);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [busy, setBusy] = useState(false);
  const userList = useUserList(canWrite);
  // Entries whose icon was picked automatically; it follows link and name edits.
  const autoIcons = useRef(new Set<string>());
  const iconTimer = useRef<number | undefined>(undefined);
  const inspectorRef = useRef<HTMLElement>(null);

  const drag = useRef<DragItem | null>(null);
  const [dragging, setDragging] = useState<DragItem | null>(null);
  const [entryDrop, setEntryDrop] = useState<EntryDrop | null>(null);
  const [sectionDrop, setSectionDrop] = useState<number | null>(null);

  const draftRef = useRef(draft);
  draftRef.current = draft;
  const tRef = useRef(t);
  tRef.current = t;

  const refreshAside = useCallback((signal?: AbortSignal) => {
    api
      .homeSuggestions(signal)
      .then(setSuggestions)
      .catch(() => {
        // Optional extra.
      });
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    setNotFound(false);
    api
      .home(controller.signal)
      .then((next) => {
        noteHomeAvailable(next.available);
        setView(next);
        const portal = next.portals.find((item) => item.id === id);
        if (!portal) {
          setNotFound(true);
          return;
        }
        setDraft(portal);
        setSaved(JSON.stringify(portal));
        setLoadError(null);
      })
      .catch(() => {
        if (!controller.signal.aborted) setLoadError(tRef.current("home.loadFailed"));
      });
    refreshAside(controller.signal);
    return () => controller.abort();
  }, [id, refreshAside]);

  useEffect(() => () => window.clearTimeout(iconTimer.current), []);

  const dirty = draft !== null && JSON.stringify(draft) !== saved;

  useEffect(() => {
    if (!dirty) return;
    const onUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, [dirty]);

  const problems: PortalProblems | null = useMemo(
    () => (draft ? validatePortal(draft) : null),
    [draft],
  );
  const shown = showProblems ? problems : null;

  const usedUrls = useMemo(
    () =>
      new Set(
        (draft?.sections ?? []).flatMap((section) =>
          section.entries.map((entry) => entry.url.trim().toLowerCase()),
        ),
      ),
    [draft],
  );
  const needle = query.trim().toLowerCase();
  const openSuggestions = suggestions.filter(
    (item) =>
      !usedUrls.has(item.url.trim().toLowerCase()) &&
      (!needle ||
        item.name.toLowerCase().includes(needle) ||
        item.url.toLowerCase().includes(needle)),
  );

  if (known === false || view?.available === false) return <Navigate to="/" replace />;

  function update(change: (portal: HomePortal) => HomePortal) {
    setMessage(null);
    setDraft((prev) => (prev ? change(prev) : prev));
  }

  const portal = draft;
  const total = portal ? entryCount(portal) : 0;

  function fullError(): boolean {
    if (total >= HOME_LIMITS.entries) {
      setMessage({ ok: false, text: t("home.err.tooManyEntries") });
      return true;
    }
    return false;
  }

  /** Section new entries go to: the selected entry's, else the last one. */
  function ensureTargetSection(): { portal: HomePortal; sectionId: string } | null {
    if (!portal) return null;
    const at = selected ? locate(portal, selected) : null;
    if (at) return { portal, sectionId: portal.sections[at.si].id };
    const last = portal.sections[portal.sections.length - 1];
    if (last) return { portal, sectionId: last.id };
    const section: HomeSection = { id: localId(), title: t("home.defaultSection"), entries: [] };
    return { portal: withSections(portal, [section]), sectionId: section.id };
  }

  function addEntry(entry: HomeEntry, sectionId?: string, index?: number) {
    if (fullError()) return;
    if (sectionId !== undefined) {
      update((p) => {
        const len = p.sections.find((s) => s.id === sectionId)?.entries.length ?? 0;
        return insertEntry(p, sectionId, index ?? len, entry);
      });
    } else {
      const target = ensureTargetSection();
      if (!target) return;
      const len = target.portal.sections.find((s) => s.id === target.sectionId)?.entries.length ?? 0;
      setMessage(null);
      setDraft(insertEntry(target.portal, target.sectionId, len, entry));
    }
    select(entry.id);
  }

  function select(entryId: string) {
    setSelected(entryId);
    setPanel("entry");
    if (window.matchMedia("(max-width: 1200px)").matches) {
      window.requestAnimationFrame(() =>
        inspectorRef.current?.scrollIntoView({ behavior: "smooth", block: "start" }),
      );
    }
  }

  async function addSuggestion(item: HomeSuggestion, sectionId?: string, index?: number) {
    const [entry] = await entriesFromSuggestions([item], symbols);
    if (entry) addEntry(entry, sectionId, index);
  }

  function addLink(sectionId?: string, index?: number) {
    const id = localId();
    autoIcons.current.add(id);
    addEntry(
      {
        id,
        title: "",
        url: "",
        description: "",
        icon: { kind: "symbol", name: "link", value: "", color: "slate" },
        check: true,
      },
      sectionId,
      index,
    );
  }

  function changeEntry(entryId: string, patch: Partial<HomeEntry>) {
    update((p) => patchEntry(p, entryId, patch));
    if (patch.icon) {
      autoIcons.current.delete(entryId);
      return;
    }
    if (!autoIcons.current.has(entryId) || (patch.url === undefined && patch.title === undefined)) {
      return;
    }
    window.clearTimeout(iconTimer.current);
    iconTimer.current = window.setTimeout(() => {
      const current = draftRef.current;
      const at = current ? locate(current, entryId) : null;
      if (!current || !at) return;
      const entry = current.sections[at.si].entries[at.ei];
      const title = entry.title.trim() || titleFromUrl(entry.url);
      if (!title) return;
      void smartIcon(title, entry.url, symbols, colorFor(title)).then((icon) => {
        if (!autoIcons.current.has(entryId)) return;
        setDraft((cur) => (cur ? patchEntry(cur, entryId, { icon }) : cur));
      });
    }, 350);
  }

  function addSection() {
    if (!portal) return;
    if (portal.sections.length >= HOME_LIMITS.sections) {
      setMessage({ ok: false, text: t("home.err.tooManySections") });
      return;
    }
    update((p) =>
      withSections(p, [
        ...p.sections,
        { id: localId(), title: t("home.section.newTitle"), entries: [] },
      ]),
    );
  }

  // --- Drag and drop ---

  function startDrag(event: DragEvent, item: DragItem) {
    if (!canWrite) {
      event.preventDefault();
      return;
    }
    event.stopPropagation();
    drag.current = item;
    setDragging(item);
    event.dataTransfer.effectAllowed = "copyMove";
    event.dataTransfer.setData("text/plain", item.kind);
  }

  function endDrag() {
    drag.current = null;
    setDragging(null);
    setEntryDrop(null);
    setSectionDrop(null);
  }

  const carriesEntry = (item: DragItem | null) =>
    item !== null && (item.kind === "entry" || item.kind === "suggestion" || item.kind === "link");

  function setDrop(next: EntryDrop) {
    setEntryDrop((prev) =>
      prev && prev.section === next.section && prev.index === next.index ? prev : next,
    );
  }

  function onTileOver(event: DragEvent<HTMLElement>, sectionId: string, index: number) {
    if (!carriesEntry(drag.current)) return;
    event.preventDefault();
    event.stopPropagation();
    const rect = event.currentTarget.getBoundingClientRect();
    const after = event.clientX > rect.left + rect.width / 2;
    setDrop({ section: sectionId, index: index + (after ? 1 : 0) });
  }

  function onSectionOver(event: DragEvent<HTMLElement>, section: HomeSection, index: number) {
    const item = drag.current;
    if (!item) return;
    if (item.kind === "section") {
      event.preventDefault();
      const rect = event.currentTarget.getBoundingClientRect();
      const after = event.clientY > rect.top + rect.height / 2;
      const next = index + (after ? 1 : 0);
      setSectionDrop((prev) => (prev === next ? prev : next));
      return;
    }
    if (carriesEntry(item)) {
      event.preventDefault();
      if (!entryDrop || entryDrop.section !== section.id) {
        setDrop({ section: section.id, index: section.entries.length });
      }
    }
  }

  function onSectionDrop(event: DragEvent) {
    // New sections are handled by the canvas.
    if (drag.current?.kind === "newSection") return;
    event.preventDefault();
    event.stopPropagation();
    const item = drag.current;
    const entryTarget = entryDrop;
    const sectionTarget = sectionDrop;
    endDrag();
    if (!item) return;
    if (item.kind === "section" && sectionTarget !== null) {
      update((p) => moveSection(p, item.id, sectionTarget));
      return;
    }
    if (!entryTarget) return;
    if (item.kind === "entry") {
      update((p) => moveEntry(p, item.id, entryTarget.section, entryTarget.index));
      setSelected(item.id);
      setPanel("entry");
    } else if (item.kind === "suggestion") {
      void addSuggestion(item.item, entryTarget.section, entryTarget.index);
    } else if (item.kind === "link") {
      addLink(entryTarget.section, entryTarget.index);
    }
  }

  function onCanvasOver(event: DragEvent) {
    if (drag.current?.kind === "newSection") event.preventDefault();
  }

  function onCanvasDrop(event: DragEvent) {
    const item = drag.current;
    if (item?.kind !== "newSection") return;
    event.preventDefault();
    endDrag();
    addSection();
  }

  // --- Save ---

  async function save() {
    if (!portal || !problems) return;
    if (problems.count > 0) {
      setShowProblems(true);
      setMessage({ ok: false, text: t("home.err.fix") });
      const badEntry = Object.keys(problems.entries)[0];
      if (Object.keys(problems.portal).length > 0) setPanel("portal");
      else if (badEntry) {
        setSelected(badEntry);
        setPanel("entry");
      }
      return;
    }
    const at = selected ? locate(portal, selected) : null;
    setSaving(true);
    setMessage(null);
    try {
      // Empty names fall back to the link.
      window.clearTimeout(iconTimer.current);
      const sections = await Promise.all(
        portal.sections.map(async (section) => ({
          ...section,
          entries: await Promise.all(
            section.entries.map(async (entry) => {
              const title = (
                entry.title.trim() ||
                titleFromUrl(entry.url) ||
                t("home.entry.newTitle")
              ).slice(0, HOME_LIMITS.title);
              // Auto icon still pending (saved right after typing).
              const icon = autoIcons.current.has(entry.id)
                ? await smartIcon(title, entry.url, symbols, colorFor(title))
                : entry.icon;
              return { ...entry, title, icon, url: entry.url.trim() };
            }),
          ),
        })),
      );
      const result = await api.updateHomePortal(
        toWire({ ...portal, name: portal.name.trim(), sections }),
      );
      setDraft(result);
      setSaved(JSON.stringify(result));
      setShowProblems(false);
      setMessage({ ok: true, text: t("home.saved") });
      autoIcons.current.clear();
      if (at) setSelected(result.sections[at.si]?.entries[at.ei]?.id ?? null);
      api
        .home()
        .then((next) => setView(next))
        .catch(() => {
          // Keep the old view.
        });
      refreshAside();
    } catch (err) {
      setMessage({ ok: false, text: apiErrorText(err) ?? t("common.saveFailed") });
    } finally {
      setSaving(false);
    }
  }

  function discard() {
    if (!saved) return;
    const restored = JSON.parse(saved) as HomePortal;
    setDraft(restored);
    setShowProblems(false);
    setMessage(null);
    if (selected && !locate(restored, selected)) setSelected(null);
  }

  async function confirmAction() {
    if (!confirm || !portal) return;
    if (confirm.kind === "section") {
      const sectionId = confirm.id;
      update((p) => withSections(p, p.sections.filter((s) => s.id !== sectionId)));
      if (selected) {
        const at = locate(portal, selected);
        if (at && portal.sections[at.si].id === sectionId) setSelected(null);
      }
      setConfirm(null);
      return;
    }
    if (confirm.kind === "leave") {
      const to = confirm.to;
      setConfirm(null);
      navigate(to);
      return;
    }
    setBusy(true);
    try {
      await api.deleteHomePortal(portal.id);
      setSaved("");
      setDraft(null);
      navigate("/justhome");
    } catch (err) {
      setMessage({ ok: false, text: apiErrorText(err) ?? t("common.saveFailed") });
      setConfirm(null);
    } finally {
      setBusy(false);
    }
  }

  function leaveTo(to: string) {
    if (dirty && canWrite) setConfirm({ kind: "leave", to });
    else navigate(to);
  }

  // --- Render ---

  const crumb = (
    <Link
      to="/justhome"
      className={styles.crumb}
      onClick={(event) => {
        event.preventDefault();
        leaveTo("/justhome");
      }}
    >
      {UI.back}
      {t("home.title")}
    </Link>
  );

  if (notFound || (loadError && !portal)) {
    return (
      <div className={styles.page}>
        {crumb}
        <p className={styles.banner} role="alert">
          {notFound ? t("home.notFound") : loadError}
        </p>
      </div>
    );
  }

  if (!portal || !view) {
    return (
      <div className={styles.page}>
        {crumb}
        <p className={styles.muted}>{t("common.loading")}</p>
      </div>
    );
  }

  const selection = selected ? locate(portal, selected) : null;
  const selectedEntry = selection ? portal.sections[selection.si].entries[selection.ei] : null;
  const conflict = view.hostConflicts.includes(portal.host);
  const address = portalUrl(portal.host);

  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <div className={styles.headerText}>
          {crumb}
          <h1 className={styles.title}>
            {portal.name.trim() || t("home.portal.unnamed")}
          </h1>
          <div className={styles.addressLine}>
            <span className={styles.tag} data-tone={portal.access === "public" ? "ok" : "info"}>
              {portal.access === "public" ? UI.globe : UI.lock}
              {portal.access === "public" ? t("home.access.public") : t("home.access.login")}
            </span>
            <a className={styles.hostLink} href={address} target="_blank" rel="noreferrer noopener">
              <span className={styles.hostText}>{portal.host}</span>
              {UI.external}
            </a>
            <CopyButton value={address} label={t("home.copy")} />
          </div>
        </div>
        {canWrite ? (
          <div className={styles.headerActions}>
            <span className={styles.saveState} data-dirty={dirty || undefined} role="status">
              <span className={styles.dot} data-state={dirty ? "warn" : "up"} />
              {dirty ? t("home.unsaved") : t("home.allSaved")}
            </span>
            <button
              type="button"
              className={styles.ghostButton}
              disabled={!dirty || saving}
              onClick={discard}
            >
              {t("home.discard")}
            </button>
            <button
              type="button"
              className={styles.primaryButton}
              disabled={!dirty || saving}
              onClick={() => void save()}
            >
              {saving ? t("home.saving") : t("home.save")}
            </button>
          </div>
        ) : null}
      </header>

      {!canWrite ? (
        <p className={styles.readOnly}>{isAdmin ? t("home.followerOnly") : t("home.adminOnly")}</p>
      ) : null}
      {conflict ? (
        <p className={styles.conflict} role="status">
          {UI.warn}
          <span>{t("home.conflict")}</span>
        </p>
      ) : null}
      {message ? (
        <p className={message.ok ? styles.okBanner : styles.banner} role="alert">
          {message.text}
        </p>
      ) : null}

      <div
        className={styles.builder}
        data-readonly={!canWrite || undefined}
        data-dragging={dragging ? dragging.kind : undefined}
      >
        {canWrite ? (
          <aside className={styles.panel} aria-label={t("home.palette.title")}>
            <div className={styles.panelHead}>
              <h2 className={styles.panelTitle}>{t("home.palette.detected")}</h2>
              <InfoHint label={t("home.palette.detected")} text={t("home.palette.info")} />
            </div>
            {suggestions.length > 4 ? (
              <input
                className={styles.input}
                type="search"
                value={query}
                placeholder={t("home.palette.search")}
                aria-label={t("home.palette.search")}
                onChange={(e) => setQuery(e.target.value)}
              />
            ) : null}
            {openSuggestions.length === 0 ? (
              <p className={styles.paletteEmpty}>
                {suggestions.length === 0 || !needle ? t("home.palette.none") : t("home.icon.noHits")}
              </p>
            ) : (
              <ul className={styles.paletteList}>
                {openSuggestions.map((item) => (
                  <li key={item.url}>
                    <div
                      className={styles.paletteItem}
                      role="button"
                      tabIndex={0}
                      draggable
                      aria-label={t("home.palette.addService", { name: item.name })}
                      title={t("home.palette.addService", { name: item.name })}
                      onDragStart={(e) => startDrag(e, { kind: "suggestion", item })}
                      onDragEnd={endDrag}
                      onClick={() => void addSuggestion(item)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          void addSuggestion(item);
                        }
                      }}
                    >
                      <span className={styles.tileGrip}>{UI.grip}</span>
                      <span className={styles.paletteText}>
                        <strong>{item.name}</strong>
                        <span className={styles.tileHost}>{hostOf(item.url)}</span>
                      </span>
                      <span className={styles.paletteAdd}>{UI.plus}</span>
                    </div>
                  </li>
                ))}
              </ul>
            )}

            <h2 className={styles.panelTitle}>{t("home.palette.blocks")}</h2>
            <div className={styles.blocks}>
              <button
                type="button"
                className={styles.block}
                draggable
                onDragStart={(e) => startDrag(e, { kind: "link" })}
                onDragEnd={endDrag}
                onClick={() => addLink()}
              >
                {UI.link}
                <span>{t("home.palette.link")}</span>
              </button>
              <button
                type="button"
                className={styles.block}
                draggable
                onDragStart={(e) => startDrag(e, { kind: "newSection" })}
                onDragEnd={endDrag}
                onClick={addSection}
              >
                {UI.layout}
                <span>{t("home.palette.section")}</span>
              </button>
            </div>
            <p className={styles.fieldHint}>{t("home.palette.hint")}</p>
          </aside>
        ) : null}

        <div className={styles.canvas} onDragOver={onCanvasOver} onDrop={onCanvasDrop}>
          <div className={styles.canvasTool}>
            <span>
              {t("home.builder.counts", {
                sections: portal.sections.length,
                entries: total,
              })}
            </span>
            <span>{canWrite ? t("home.builder.dragHint") : t("home.builder.clickHint")}</span>
          </div>
          {shown?.portal.sections || shown?.portal.entries ? (
            <p className={styles.fieldError}>{t(shown.portal.sections ?? shown.portal.entries!)}</p>
          ) : null}

          {portal.sections.length === 0 ? (
            <p className={styles.sectionEmpty}>
              {canWrite ? t("home.canvas.emptyEdit") : t("home.section.empty")}
            </p>
          ) : null}

          {portal.sections.map((section, si) => (
            <SectionCard
              key={section.id}
              section={section}
              index={si}
              count={portal.sections.length}
              canWrite={canWrite}
              problem={shown?.sections[section.id]}
              target={entryDrop?.section === section.id}
              dropEdge={
                sectionDrop === si
                  ? "before"
                  : sectionDrop === si + 1 && si === portal.sections.length - 1
                    ? "after"
                    : undefined
              }
              dragging={dragging?.kind === "section" && dragging.id === section.id}
              onRename={(title) =>
                update((p) =>
                  withSections(
                    p,
                    p.sections.map((s) => (s.id === section.id ? { ...s, title } : s)),
                  ),
                )
              }
              onMove={(to) => update((p) => moveSection(p, section.id, to))}
              onRemove={() =>
                section.entries.length > 0
                  ? setConfirm({ kind: "section", id: section.id })
                  : update((p) => withSections(p, p.sections.filter((s) => s.id !== section.id)))
              }
              onDragStart={(e) => startDrag(e, { kind: "section", id: section.id })}
              onDragEnd={endDrag}
              onDragOver={(e) => onSectionOver(e, section, si)}
              onDrop={onSectionDrop}
            >
              <div className={styles.tileGrid}>
                {section.entries.map((entry, ei) => (
                  <FragmentWithDrop
                    key={entry.id}
                    show={entryDrop?.section === section.id && entryDrop.index === ei}
                    label={t("home.builder.dropHere")}
                  >
                    <EntryTile
                      entry={entry}
                      symbols={symbols}
                      status={entry.check ? status[entry.id] : undefined}
                      selected={selected === entry.id}
                      invalid={Boolean(shown?.entries[entry.id])}
                      canWrite={canWrite}
                      dragging={dragging?.kind === "entry" && dragging.id === entry.id}
                      t={t}
                      onSelect={() => select(entry.id)}
                      onDragStart={(e) => startDrag(e, { kind: "entry", id: entry.id })}
                      onDragEnd={endDrag}
                      onDragOver={(e) => onTileOver(e, section.id, ei)}
                      onDrop={onSectionDrop}
                    />
                  </FragmentWithDrop>
                ))}
                {entryDrop?.section === section.id && entryDrop.index >= section.entries.length ? (
                  <DropSlot label={t("home.builder.dropHere")} />
                ) : null}
                {section.entries.length === 0 && entryDrop?.section !== section.id ? (
                  <p className={styles.sectionEmpty}>
                    {canWrite ? t("home.section.emptyEdit") : t("home.section.empty")}
                  </p>
                ) : null}
              </div>
            </SectionCard>
          ))}

          {canWrite ? (
            <button
              type="button"
              className={styles.addSection}
              data-over={dragging?.kind === "newSection" || undefined}
              onClick={addSection}
            >
              {UI.plus}
              {dragging?.kind === "newSection" ? t("home.section.dropNew") : t("home.section.add")}
            </button>
          ) : null}
        </div>

        <aside className={styles.panel} ref={inspectorRef} aria-label={t("home.panel.title")}>
          <div className={styles.tabs} role="group" aria-label={t("home.panel.title")}>
            <button
              type="button"
              aria-pressed={panel === "entry"}
              data-on={panel === "entry" || undefined}
              onClick={() => setPanel("entry")}
            >
              {t("home.panel.entry")}
            </button>
            <button
              type="button"
              aria-pressed={panel === "portal"}
              data-on={panel === "portal" || undefined}
              onClick={() => setPanel("portal")}
            >
              {t("home.panel.portal")}
            </button>
          </div>

          {panel === "entry" ? (
            selectedEntry && selection ? (
              <EntryPanel
                key={selectedEntry.id}
                entry={selectedEntry}
                portal={portal}
                position={selection}
                symbols={symbols}
                status={selectedEntry.check ? status[selectedEntry.id] : undefined}
                problems={shown?.entries[selectedEntry.id]}
                canWrite={canWrite}
                t={t}
                onChange={(patch) => changeEntry(selectedEntry.id, patch)}
                onPickIcon={() => setPicker(true)}
                onMove={(sectionId, index) =>
                  update((p) => moveEntry(p, selectedEntry.id, sectionId, index))
                }
                onRemove={() => {
                  autoIcons.current.delete(selectedEntry.id);
                  update((p) => removeEntry(p, selectedEntry.id));
                  setSelected(null);
                }}
              />
            ) : (
              <div className={styles.panelEmpty}>
                <span className={styles.panelEmptyIcon} aria-hidden="true">
                  {UI.edit}
                </span>
                <p>{canWrite ? t("home.panel.noEntry") : t("home.panel.noEntryRead")}</p>
              </div>
            )
          ) : (
            <PortalPanel
              portal={portal}
              problems={shown?.portal}
              userList={userList}
              canWrite={canWrite}
              onChange={(patch) => update((p) => ({ ...p, ...patch }))}
              onDelete={() => setConfirm({ kind: "portal" })}
            />
          )}
        </aside>
      </div>

      {picker && selectedEntry && canWrite ? (
        <HomeIconPicker
          icon={selectedEntry.icon}
          title={selectedEntry.title}
          subtitle={hostOf(selectedEntry.url)}
          symbols={symbols}
          onClose={() => setPicker(false)}
          onApply={(icon) => {
            changeEntry(selectedEntry.id, { icon });
            setPicker(false);
          }}
        />
      ) : null}

      {confirm ? (
        <ConfirmDialog
          title={
            confirm.kind === "portal"
              ? t("home.delete.title")
              : confirm.kind === "section"
                ? t("home.section.removeTitle")
                : t("home.leave.title")
          }
          body={
            confirm.kind === "portal"
              ? t("home.delete.body", { name: portal.name, host: portal.host })
              : confirm.kind === "section"
                ? t("home.section.removeBody", {
                    n: portal.sections.find((s) => s.id === confirm.id)?.entries.length ?? 0,
                  })
                : t("home.leave.body")
          }
          confirmLabel={
            confirm.kind === "portal"
              ? t("home.delete.confirm")
              : confirm.kind === "section"
                ? t("home.section.removeConfirm")
                : t("home.leave.confirm")
          }
          cancelLabel={t("home.cancel")}
          busy={busy}
          onConfirm={() => void confirmAction()}
          onCancel={() => setConfirm(null)}
        />
      ) : null}
    </div>
  );
}

function DropSlot({ label }: { label: string }) {
  return (
    <div
      className={styles.dropSlot}
      onDragOver={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      {label}
    </div>
  );
}

function FragmentWithDrop({
  show,
  label,
  children,
}: {
  show: boolean;
  label: string;
  children: ReactNode;
}) {
  return (
    <>
      {show ? <DropSlot label={label} /> : null}
      {children}
    </>
  );
}

function SectionCard({
  section,
  index,
  count,
  canWrite,
  problem,
  target,
  dropEdge,
  dragging,
  children,
  onRename,
  onMove,
  onRemove,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
}: {
  section: HomeSection;
  index: number;
  count: number;
  canWrite: boolean;
  problem?: MessageKey;
  target: boolean;
  dropEdge?: "before" | "after";
  dragging: boolean;
  children: ReactNode;
  onRename: (title: string) => void;
  onMove: (to: number) => void;
  onRemove: () => void;
  onDragStart: (event: DragEvent) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent<HTMLElement>) => void;
  onDrop: (event: DragEvent) => void;
}) {
  const { t } = useI18n();
  const n = section.entries.length;
  return (
    <section
      className={styles.section}
      data-drop={dropEdge}
      data-target={target || undefined}
      data-dragging={dragging || undefined}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      <div className={styles.sectionHead}>
        {canWrite ? (
          <span
            className={styles.grip}
            draggable
            onDragStart={onDragStart}
            onDragEnd={onDragEnd}
            title={t("home.section.drag")}
            aria-hidden="true"
          >
            {UI.grip}
          </span>
        ) : null}
        <input
          className={styles.sectionTitle}
          value={section.title}
          maxLength={HOME_LIMITS.title}
          placeholder={t("home.section.untitled")}
          aria-label={t("home.section.name")}
          title={canWrite ? t("home.section.rename") : undefined}
          readOnly={!canWrite}
          data-invalid={problem ? true : undefined}
          onChange={(e) => onRename(e.target.value)}
        />
        <span className={styles.sectionCount}>
          {n === 1 ? t("home.entriesOne") : t("home.entries", { n })}
        </span>
        {canWrite ? (
          <span className={styles.sectionTools}>
            <button
              type="button"
              className={styles.iconButton}
              aria-label={t("home.section.up")}
              title={t("home.section.up")}
              disabled={index === 0}
              onClick={() => onMove(index - 1)}
            >
              {UI.up}
            </button>
            <button
              type="button"
              className={styles.iconButton}
              aria-label={t("home.section.down")}
              title={t("home.section.down")}
              disabled={index === count - 1}
              onClick={() => onMove(index + 2)}
            >
              {UI.down}
            </button>
            <button
              type="button"
              className={styles.iconButton}
              data-danger
              aria-label={t("home.section.remove")}
              title={t("home.section.remove")}
              onClick={onRemove}
            >
              {UI.trash}
            </button>
          </span>
        ) : null}
      </div>
      {problem ? <p className={styles.fieldError}>{t(problem)}</p> : null}
      {children}
    </section>
  );
}

function EntryTile({
  entry,
  symbols,
  status,
  selected,
  invalid,
  canWrite,
  dragging,
  t,
  onSelect,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
}: {
  entry: HomeEntry;
  symbols: HomeSymbol[];
  status: HomeEntryStatus | undefined;
  selected: boolean;
  invalid: boolean;
  canWrite: boolean;
  dragging: boolean;
  t: Translate;
  onSelect: () => void;
  onDragStart: (event: DragEvent) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent<HTMLElement>) => void;
  onDrop: (event: DragEvent) => void;
}) {
  function onKey(event: KeyboardEvent) {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect();
    }
  }
  const title = entry.title.trim() || titleFromUrl(entry.url);
  const host = hostOf(entry.url);
  return (
    <div
      className={styles.tile}
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      data-selected={selected || undefined}
      data-invalid={invalid || undefined}
      data-dragging={dragging || undefined}
      draggable={canWrite}
      onClick={onSelect}
      onKeyDown={onKey}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      {canWrite ? <span className={styles.tileGrip}>{UI.grip}</span> : null}
      <HomeIconView icon={entry.icon} symbols={symbols} />
      <span className={styles.tileText}>
        <strong data-placeholder={!title || undefined}>{title || t("home.entry.newTitle")}</strong>
        <span className={styles.tileHost}>{host || t("home.entry.noLink")}</span>
      </span>
      {entry.check && host ? (
        <StatusDot state={status?.state ?? "unknown"} label={stateLabel(t, status)} />
      ) : null}
    </div>
  );
}

function Field({
  label,
  error,
  hint,
  children,
}: {
  label: string;
  error?: MessageKey;
  hint?: ReactNode;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const id = useId();
  const field = isValidElement<Record<string, unknown>>(children)
    ? cloneElement(children, {
        "aria-invalid": error ? true : undefined,
        "aria-describedby": error || hint ? id : undefined,
      })
    : children;
  return (
    <label className={styles.formField}>
      <span className={styles.fieldLabel}>{label}</span>
      {field}
      {error ? (
        <span id={id} className={styles.fieldError}>
          {t(error)}
        </span>
      ) : hint ? (
        <span id={id} className={styles.fieldHint}>
          {hint}
        </span>
      ) : null}
    </label>
  );
}

function EntryPanel({
  entry,
  portal,
  position,
  symbols,
  status,
  problems,
  canWrite,
  t,
  onChange,
  onPickIcon,
  onMove,
  onRemove,
}: {
  entry: HomeEntry;
  portal: HomePortal;
  position: { si: number; ei: number };
  symbols: HomeSymbol[];
  status: HomeEntryStatus | undefined;
  problems?: Partial<Record<EntryField, MessageKey>>;
  canWrite: boolean;
  t: Translate;
  onChange: (patch: Partial<HomeEntry>) => void;
  onPickIcon: () => void;
  onMove: (sectionId: string, index: number) => void;
  onRemove: () => void;
}) {
  const section = portal.sections[position.si];
  const last = section.entries.length - 1;
  const link = linkOf(entry.url);
  const autoTitle = titleFromUrl(entry.url);
  const urlRef = useRef<HTMLInputElement>(null);

  // A fresh link starts in the link field.
  useEffect(() => {
    if (canWrite && !entry.url) urlRef.current?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <fieldset className={styles.panelBody} disabled={!canWrite}>
      <div className={styles.entryHead}>
        <HomeIconView icon={entry.icon} symbols={symbols} size="lg" />
        <span className={styles.entryHeadText}>
          <strong>{entry.title.trim() || autoTitle || t("home.entry.newTitle")}</strong>
          <span className={styles.muted}>{iconLabel(entry.icon, symbols, t)}</span>
          {canWrite ? (
            <button type="button" className={styles.smallButton} onClick={onPickIcon}>
              {t("home.entry.changeIcon")}
            </button>
          ) : null}
        </span>
      </div>
      {problems?.icon ? <span className={styles.fieldError}>{t(problems.icon)}</span> : null}

      <Field
        label={t("home.entry.url")}
        error={problems?.url}
        hint={
          link ? (
            <>
              {t("home.entry.opens")} <span className={styles.mono}>{link}</span>
            </>
          ) : (
            t("home.entry.urlHint")
          )
        }
      >
        <input
          ref={urlRef}
          className={`${styles.input} ${styles.monoInput}`}
          value={entry.url}
          maxLength={HOME_LIMITS.url}
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          inputMode="url"
          placeholder={t("home.entry.urlPlaceholder")}
          data-invalid={problems?.url ? true : undefined}
          onChange={(e) => onChange({ url: e.target.value })}
        />
      </Field>
      <Field
        label={t("home.entry.title")}
        error={problems?.title}
        hint={!entry.title.trim() && autoTitle ? t("home.entry.titleAuto") : undefined}
      >
        <input
          className={styles.input}
          value={entry.title}
          maxLength={HOME_LIMITS.title}
          placeholder={autoTitle || t("home.entry.titlePlaceholder")}
          data-invalid={problems?.title ? true : undefined}
          onChange={(e) => onChange({ title: e.target.value })}
        />
      </Field>
      <Field label={t("home.entry.description")} error={problems?.description}>
        <input
          className={styles.input}
          value={entry.description}
          maxLength={HOME_LIMITS.description}
          placeholder={t("home.entry.descriptionPlaceholder")}
          data-invalid={problems?.description ? true : undefined}
          onChange={(e) => onChange({ description: e.target.value })}
        />
      </Field>
      <div className={styles.switchRow}>
        <span>
          <span className={styles.switchLabel}>
            {t("home.entry.check")}
            <InfoHint label={t("home.entry.check")} text={t("home.entry.checkInfo")} />
          </span>
          <span className={styles.fieldHint}>
            {entry.check ? (
              <span className={styles.statusLine}>
                <span className={styles.dot} data-state={status?.state ?? "unknown"} />
                {stateLabel(t, status)}
              </span>
            ) : (
              t("home.entry.checkHint")
            )}
          </span>
        </span>
        <Toggle
          label={t("home.entry.check")}
          checked={entry.check}
          disabled={!canWrite}
          onChange={(check) => onChange({ check })}
        />
      </div>
      {canWrite ? (
        <div className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.entry.position")}</span>
          <div className={styles.moveRow}>
            <button
              type="button"
              className={styles.iconButton}
              aria-label={t("home.entry.earlier")}
              title={t("home.entry.earlier")}
              disabled={position.ei === 0}
              onClick={() => onMove(section.id, position.ei - 1)}
            >
              {UI.left}
            </button>
            <button
              type="button"
              className={styles.iconButton}
              aria-label={t("home.entry.later")}
              title={t("home.entry.later")}
              disabled={position.ei === last}
              onClick={() => onMove(section.id, position.ei + 2)}
            >
              {UI.right}
            </button>
            {portal.sections.length > 1 ? (
              <select
                className={styles.select}
                value={section.id}
                aria-label={t("home.entry.section")}
                onChange={(e) => {
                  const target = portal.sections.find((s) => s.id === e.target.value);
                  if (target) onMove(target.id, target.entries.length);
                }}
              >
                {portal.sections.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.title || t("home.section.untitled")}
                  </option>
                ))}
              </select>
            ) : null}
          </div>
        </div>
      ) : null}
      {canWrite ? (
        <button type="button" className={styles.dangerButton} onClick={onRemove}>
          {UI.trash}
          {t("home.entry.remove")}
        </button>
      ) : null}
    </fieldset>
  );
}

function PortalPanel({
  portal,
  problems,
  userList,
  canWrite,
  onChange,
  onDelete,
}: {
  portal: HomePortal;
  problems?: PortalProblems["portal"];
  userList: ReturnType<typeof useUserList>;
  canWrite: boolean;
  onChange: (patch: Partial<HomePortal>) => void;
  onDelete: () => void;
}) {
  const { t } = useI18n();
  return (
    <fieldset className={styles.panelBody} disabled={!canWrite}>
      <Field label={t("home.portal.name")} error={problems?.name}>
        <input
          className={styles.input}
          value={portal.name}
          maxLength={HOME_LIMITS.title}
          data-invalid={problems?.name ? true : undefined}
          onChange={(e) => onChange({ name: e.target.value })}
        />
      </Field>
      <div className={styles.formField}>
        <span className={styles.fieldLabel}>
          {t("home.portal.address")}
          <InfoHint label={t("home.portal.address")} text={t("home.reach.hint")} />
        </span>
        <div
          className={styles.addressBox}
          data-size="sm"
          data-invalid={problems?.host ? true : undefined}
        >
          <label className={styles.addressEdit}>
            <input
              className={styles.addressInput}
              value={hostLabel(portal.host)}
              maxLength={63}
              spellCheck={false}
              autoCapitalize="off"
              aria-label={t("home.portal.address")}
              aria-invalid={problems?.host ? true : undefined}
              onChange={(e) => onChange({ host: cleanLabel(e.target.value) + PORTAL_DOMAIN })}
              onBlur={() =>
                onChange({ host: hostLabel(portal.host).replace(/^-+|-+$/g, "") + PORTAL_DOMAIN })
              }
            />
            <span className={styles.addressSuffix} aria-hidden="true">
              {PORTAL_DOMAIN}
            </span>
          </label>
        </div>
        {problems?.host ? (
          <span className={styles.fieldError}>{t(problems.host)}</span>
        ) : (
          <span className={styles.fieldHint}>{t("home.portal.addressHint")}</span>
        )}
      </div>
      <div className={styles.formField}>
        <span className={styles.fieldLabel} id={`${portal.id}-who`}>
          {t("home.create.who")}
        </span>
        <AccessChoice
          labelledBy={`${portal.id}-who`}
          value={portal.access}
          disabled={!canWrite}
          compact
          onChange={(access) => onChange({ access })}
        />
      </div>
      {portal.access === "login" ? (
        <UserPicker
          users={portal.users}
          list={canWrite ? userList : "unavailable"}
          disabled={!canWrite}
          onChange={(users) => onChange({ users })}
        />
      ) : null}
      {canWrite ? (
        <button type="button" className={styles.dangerButton} onClick={onDelete}>
          {UI.trash}
          {t("home.delete.action")}
        </button>
      ) : null}
    </fieldset>
  );
}
