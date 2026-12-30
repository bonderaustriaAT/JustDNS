// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { lazy, Suspense, useCallback, useEffect, useMemo, useState, type FormEvent, type DragEvent } from "react";
import { NavLink } from "react-router-dom";

import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import { api, ApiError, apiErrorText, type ConnectFolder, type ConnectHost, type ConnectReach, type ConnectScript, type ConnectScriptRun, type ConnectView } from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useSettings } from "../state/settings";
import { ConnectHostDialog } from "./ConnectHostDialog";
import { ConnectManage } from "./ConnectManage";
import { ConnectScripts, HostRunDialog, ScriptRunPanel } from "./ConnectScripts";
import scriptStyles from "./ConnectScripts.module.css";
import type { SessionStatus } from "./ConnectTerminal";
import styles from "./JustConnect.module.css";

// xterm.js only loads once a session opens.
const ConnectTerminal = lazy(() => import("./ConnectTerminal"));
const ConnectFiles = lazy(() => import("./ConnectFiles").then((m) => ({ default: m.ConnectFiles })));

interface Tab {
  key: string;
  hostId: string;
  /** Kept for a host deleted while open. */
  name: string;
  type: "terminal" | "files";
}

type Dialog = { kind: "host"; host?: ConnectHost; duplicate?: boolean } | { kind: "folder"; folder?: ConnectFolder } | null;

const PRIVATE_GROUP = "__private";
/** Tree reachability refresh. */
const PROBE_EVERY_MS = 60_000;
const FAV_KEY = "justconnect-favorites";

function loadFavorites(): Set<string> {
  try {
    const raw = localStorage.getItem(FAV_KEY);
    return raw ? new Set(JSON.parse(raw) as string[]) : new Set();
  } catch { return new Set(); }
}

function saveFavorites(favs: Set<string>) {
  localStorage.setItem(FAV_KEY, JSON.stringify([...favs]));
}

export function JustConnect() {
  const { t } = useI18n();
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.justConnect?.enabled ?? false;

  const [view, setView] = useState<ConnectView | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [status, setStatus] = useState<Record<string, SessionStatus>>({});
  const [dialog, setDialog] = useState<Dialog>(null);
  const [managing, setManaging] = useState(false);
  const [showScripts, setShowScripts] = useState(false);
  const [reach, setReach] = useState<Record<string, ConnectReach>>({});
  // Rechtsklick am Host: Menue, danach Script-Dialog und Ergebnis
  const [menu, setMenu] = useState<{ host: ConnectHost; x: number; y: number } | null>(null);
  const [scripts, setScripts] = useState<ConnectScript[]>([]);
  const [menuRun, setMenuRun] = useState<{ script: ConnectScript; host: ConnectHost } | null>(null);
  const [menuResult, setMenuResult] = useState<ConnectScriptRun | null>(null);

  // Favorites (localStorage)
  const [favorites, setFavorites] = useState<Set<string>>(loadFavorites);
  const toggleFav = useCallback((id: string) => {
    setFavorites((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id); else next.add(id);
      saveFavorites(next);
      return next;
    });
  }, []);

  // Tag filter
  const [tagFilter, setTagFilter] = useState<string | null>(null);

  // Bulk selection
  const [bulkMode, setBulkMode] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const toggleSelect = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  }, []);

  // Drag-and-drop host between folders
  const [dragHostId, setDragHostId] = useState<string | null>(null);
  const [dragOverFolder, setDragOverFolder] = useState<string | null>(null);

  // Drag-and-drop tabs
  const [dragTabKey, setDragTabKey] = useState<string | null>(null);
  const [dragOverTabKey, setDragOverTabKey] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      setView(await api.connect());
      setLoadError(null);
    } catch (e) {
      setLoadError(apiErrorText(e) ?? String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  // Saved port of each host, checked by the server (TCP only).
  const probeIds = useMemo(
    () =>
      (view?.hosts ?? [])
        .filter((h) => h.rights.connect)
        .map((h) => `${h.id}|${h.address}|${h.port}`)
        .join(","),
    [view?.hosts],
  );
  useEffect(() => {
    if (!moduleOn || managing || !probeIds) return;
    let stale = false;
    const run = () => {
      if (document.hidden) return;
      api
        .probeConnectHosts(probeIds.split(",").map((key) => key.split("|")[0]))
        .then((r) => {
          if (!stale) setReach(r.results);
        })
        .catch(() => undefined);
    };
    run();
    const timer = window.setInterval(run, PROBE_EVERY_MS);
    document.addEventListener("visibilitychange", run);
    return () => {
      stale = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", run);
    };
  }, [probeIds, moduleOn, managing]);

  // A host gone from the view (deleted, rights revoked): its tab closes.
  useEffect(() => {
    if (!view) return;
    const known = new Set(view.hosts.map((h) => h.id));
    setTabs((list) => (list.every((tab) => known.has(tab.hostId)) ? list : list.filter((tab) => known.has(tab.hostId))));
  }, [view]);
  useEffect(() => {
    if (activeKey && !tabs.some((tab) => tab.key === activeKey)) setActiveKey(tabs[0]?.key ?? null);
  }, [tabs, activeKey]);

  // Scripts fuer das Rechtsklick-Menue, nur fuer Administratoren
  useEffect(() => {
    if (!moduleOn || !view?.me.isAdmin) return;
    let stale = false;
    api
      .listConnectScripts()
      .then((res) => {
        if (!stale) setScripts(res.scripts);
      })
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [moduleOn, view?.me.isAdmin, showScripts]);

  // Menue schliesst bei Klick, Scrollen oder Escape
  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenu(null);
    };
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [menu]);

  // All tags across hosts
  const allTags = useMemo(() => {
    if (!view) return [];
    const set = new Set<string>();
    for (const h of view.hosts) for (const tag of h.tags ?? []) set.add(tag);
    return [...set].sort();
  }, [view]);

  // DnD: host in neuen Ordner verschieben
  async function moveHostToFolder(hostId: string, folderId: string) {
    const host = view?.hosts.find((h) => h.id === hostId);
    if (!host || host.folder === folderId) return;
    try {
      await api.updateConnectHost(hostId, {
        name: host.name,
        address: host.address,
        port: host.port,
        username: host.username,
        folder: folderId,
        credential: host.credential?.id ?? null,
        tags: host.tags,
      });
      void reload();
    } catch (e) {
      setLoadError(apiErrorText(e) ?? String(e));
    }
  }

  // Bulk-Aktionen
  async function bulkDelete() {
    for (const id of selected) {
      try { await api.deleteConnectHost(id); } catch {}
    }
    setSelected(new Set());
    setBulkMode(false);
    void reload();
  }

  async function bulkMove(folderId: string) {
    for (const id of selected) {
      const host = view?.hosts.find((h) => h.id === id);
      if (!host || host.folder === folderId) continue;
      try {
        await api.updateConnectHost(id, {
          name: host.name,
          address: host.address,
          port: host.port,
          username: host.username,
          folder: folderId,
          credential: host.credential?.id ?? null,
          tags: host.tags,
        });
      } catch {}
    }
    setSelected(new Set());
    setBulkMode(false);
    void reload();
  }

  async function runFromMenu(script: ConnectScript, hostIds: string[], params: Record<string, string>) {
    setMenuRun(null);
    try {
      setMenuResult(await api.runConnectScript(script.id, { hosts: hostIds, parameters: params }));
    } catch (e) {
      setLoadError(apiErrorText(e) ?? String(e));
    }
  }

  const hostsById = useMemo(
    () => new Map((view?.hosts ?? []).map((h) => [h.id, h])),
    [view?.hosts],
  );

  const groups = useMemo(() => {
    if (!view) return [];
    const needle = query.trim().toLowerCase();
    const match = (h: ConnectHost) => {
      if (needle && !h.name.toLowerCase().includes(needle) && !h.address.toLowerCase().includes(needle) && !h.username.toLowerCase().includes(needle)) return false;
      if (tagFilter && !(h.tags ?? []).includes(tagFilter)) return false;
      return true;
    };
    const byFavThenName = (a: ConnectHost, b: ConnectHost) => {
      const fa = favorites.has(a.id) ? 0 : 1;
      const fb = favorites.has(b.id) ? 0 : 1;
      return fa !== fb ? fa - fb : a.name.localeCompare(b.name);
    };
    const out = [...view.folders]
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((f) => ({
        id: f.id,
        name: f.name,
        folder: f as ConnectFolder | undefined,
        hosts: view.hosts.filter((h) => h.folder === f.id && match(h)).sort(byFavThenName),
      }));
    if (view.hosts.some((h) => h.private)) {
      out.push({
        id: PRIVATE_GROUP,
        name: t("connect.private"),
        folder: undefined,
        hosts: view.hosts.filter((h) => h.private && match(h)).sort(byFavThenName),
      });
    }
    return (needle || tagFilter) ? out.filter((g) => g.hosts.length > 0) : out;
  }, [view, query, t, tagFilter, favorites]);

  const locked = moduleOn && !!view && view.requireTotp && !view.unlocked;
  const canCreate = !!view && (view.me.canOwnPrivate || view.folders.some((f) => f.rights.manage));
  const canManage = !!view && (view.me.isAdmin || view.me.canOwnPrivate);

  // Ctrl+N: neue Verbindung
  useEffect(() => {
    if (!moduleOn || !canCreate) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "n" && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        setDialog({ kind: "host" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [moduleOn, canCreate]);

  function open(host: ConnectHost) {
    if (!host.rights.connect) return;
    const existing = tabs.find((tab) => tab.hostId === host.id);
    if (existing) {
      setActiveKey(existing.key);
      return;
    }
    const key = `${host.id}-${Date.now()}`;
    setTabs((list) => [...list, { key, hostId: host.id, name: host.name, type: "terminal" }]);
    setActiveKey(key);
  }

  function openFiles(host: ConnectHost) {
    if (!host.rights.connect) return;
    const key = `${host.id}-files-${Date.now()}`;
    setTabs((list) => [...list, { key, hostId: host.id, name: host.name, type: "files" }]);
    setActiveKey(key);
  }

  function close(key: string) {
    const index = tabs.findIndex((tab) => tab.key === key);
    const next = tabs.filter((tab) => tab.key !== key);
    setTabs(next);
    if (activeKey === key) setActiveKey(next[Math.min(index, next.length - 1)]?.key ?? null);
    setStatus(({ [key]: _gone, ...rest }) => rest);
  }

  const setTabStatus = useCallback((key: string, value: SessionStatus) => {
    setStatus((current) => (current[key] === value ? current : { ...current, [key]: value }));
  }, []);

  async function saved(id: string, connect: boolean) {
    setDialog(null);
    const next = await api.connect().catch(() => null);
    if (next) setView(next);
    const host = next?.hosts.find((h) => h.id === id);
    if (connect && host) open(host);
  }

  function hostStatus(hostId: string): SessionStatus | undefined {
    const tab = tabs.find((x) => x.hostId === hostId);
    return tab ? status[tab.key] : undefined;
  }

  const activeTab = tabs.find((tab) => tab.key === activeKey) ?? null;
  const activeHost = activeTab ? hostsById.get(activeTab.hostId) : undefined;
  const empty = !!view && view.hosts.length === 0;

  return (
    <div className={styles.page} data-page-wide>
      <header className={styles.header}>
        <div>
          <h1 className={styles.title}>
            {t("connect.title")}
            <InfoHint label={t("connect.title")} text={t("connect.hint")} />
          </h1>
          <p className={styles.lead}>
            {!managing
              ? t("connect.lead")
              : view?.me.isAdmin
                ? t("connect.manage.leadAdmin")
                : t("connect.manage.leadOwn")}
          </p>
        </div>
        {moduleOn && (managing || showScripts) ? (
          <div className={styles.headerActions}>
            <button type="button" className={styles.ghostButton} onClick={() => { setManaging(false); setShowScripts(false); }}>
              {t("connect.manage.back")}
            </button>
          </div>
        ) : null}
        {moduleOn && !managing && !showScripts && (canCreate || canManage) ? (
          <div className={styles.headerActions}>
            {view?.me.isAdmin ? (
              <button type="button" className={styles.ghostButton} onClick={() => setShowScripts(true)}>
                Scripts
              </button>
            ) : null}
            {canManage ? (
              <button type="button" className={styles.ghostButton} onClick={() => setManaging(true)}>
                {t("connect.manage.open")}
              </button>
            ) : null}
            {canCreate ? (
            <button
              type="button"
              className={styles.primaryButton}
              onClick={() => setDialog({ kind: "host" })}
            >
              <span aria-hidden="true">+</span>
              {t("connect.newConnection")}
            </button>
            ) : null}
          </div>
        ) : null}
      </header>

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("connect.moduleOff")}</p>
          <NavLink to="/module" className={styles.noticeLink}>
            {t("connect.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {loadError ? (
        <p className={styles.errorText} role="alert">
          {loadError}
        </p>
      ) : null}

      {managing && view ? (
        <section className={styles.manageBox}>
          <ConnectManage view={view} onChanged={reload} />
        </section>
      ) : null}

      {showScripts && view ? (
        <section className={styles.manageBox}>
          <ConnectScripts hosts={view.hosts} isAdmin={view.me.isAdmin} />
        </section>
      ) : null}

      {locked && !managing && view ? <UnlockPanel mfa={view.me.mfa} onUnlocked={() => void reload()} /> : null}

      <section className={styles.bench} hidden={managing || showScripts || locked}>
        <aside className={styles.tree}>
          <input
            className={styles.search}
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("connect.search")}
            aria-label={t("connect.search")}
          />

          {allTags.length > 0 ? (
            <div className={styles.tagBar}>
              {allTags.map((tag) => (
                <button
                  key={tag}
                  type="button"
                  className={styles.tagChip}
                  data-on={tagFilter === tag || undefined}
                  onClick={() => setTagFilter(tagFilter === tag ? null : tag)}
                >
                  {tag}
                </button>
              ))}
            </div>
          ) : null}

          {view?.me.isAdmin && moduleOn ? (
            <div className={styles.bulkBar}>
              <label className={styles.bulkToggle}>
                <input type="checkbox" checked={bulkMode} onChange={(e) => { setBulkMode(e.target.checked); if (!e.target.checked) setSelected(new Set()); }} />
                Bulk
              </label>
              {bulkMode && selected.size > 0 ? (
                <>
                  <span className={styles.bulkCount}>{selected.size}</span>
                  <select
                    className={styles.bulkSelect}
                    value=""
                    onChange={(e) => { if (e.target.value) void bulkMove(e.target.value); }}
                  >
                    <option value="">Verschieben...</option>
                    {(view?.folders ?? []).map((f) => (
                      <option key={f.id} value={f.id}>{f.name}</option>
                    ))}
                  </select>
                  <button type="button" className={styles.bulkDel} onClick={() => void bulkDelete()}>
                    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round"><polyline points="3 6 5 6 21 6" /><path d="M19 6l-2 14H7L5 6" /></svg>
                  </button>
                </>
              ) : null}
            </div>
          ) : null}

          <div className={styles.groups}>
            {empty ? (
              <p className={styles.treeNote}>
                {canCreate ? t("connect.noHosts") : t("connect.noHostsViewer")}
              </p>
            ) : null}
            {view && !empty && groups.length === 0 ? (
              <p className={styles.treeNote}>{t("connect.noMatch")}</p>
            ) : null}
            {groups.map((group) => (
              <div key={group.id} className={styles.group}>
                <div
                  className={styles.groupHead}
                  data-dragover={dragOverFolder === group.id || undefined}
                  onDragOver={(e: DragEvent) => {
                    if (!dragHostId || !group.folder) return;
                    e.preventDefault();
                    setDragOverFolder(group.id);
                  }}
                  onDragLeave={() => { if (dragOverFolder === group.id) setDragOverFolder(null); }}
                  onDrop={(e: DragEvent) => {
                    e.preventDefault();
                    setDragOverFolder(null);
                    if (dragHostId && group.folder) void moveHostToFolder(dragHostId, group.id);
                    setDragHostId(null);
                  }}
                >
                  <h2 className={styles.groupTitle}>
                    <span className={styles.groupName}>{group.name}</span>
                    <span className={styles.count}>{group.hosts.length}</span>
                  </h2>
                  {view?.me.isAdmin && moduleOn && group.folder ? (
                    <button
                      type="button"
                      className={styles.groupEdit}
                      onClick={() => setDialog({ kind: "folder", folder: group.folder })}
                      aria-label={t("connect.folder.edit", { name: group.name })}
                      title={t("connect.folder.edit", { name: group.name })}
                    >
                      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
                        <path d="M4 20h4L19 9l-4-4L4 16v4z" />
                      </svg>
                    </button>
                  ) : null}
                </div>
                {group.hosts.map((host) => {
                  const s = hostStatus(host.id);
                  const on = activeHost?.id === host.id;
                  return (
                    <div
                      key={host.id}
                      className={styles.node}
                      data-on={on || undefined}
                      draggable
                      onDragStart={(e: DragEvent) => {
                        setDragHostId(host.id);
                        e.dataTransfer.effectAllowed = "move";
                      }}
                      onDragEnd={() => { setDragHostId(null); setDragOverFolder(null); }}
                      onContextMenu={(event) => {
                        if (!moduleOn || !view?.me.isAdmin) return;
                        event.preventDefault();
                        setMenu({ host, x: event.clientX, y: event.clientY });
                      }}
                      onKeyDown={(event) => {
                        if (!moduleOn || !view?.me.isAdmin) return;
                        if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
                          event.preventDefault();
                          const rect = event.currentTarget.getBoundingClientRect();
                          setMenu({ host, x: rect.left + rect.width / 2, y: rect.bottom });
                        }
                      }}
                    >
                      {bulkMode ? (
                        <input
                          type="checkbox"
                          className={styles.bulkSelect}
                          checked={selected.has(host.id)}
                          onChange={() => toggleSelect(host.id)}
                        />
                      ) : null}
                      <button
                        type="button"
                        className={styles.favStar}
                        data-active={favorites.has(host.id) || undefined}
                        onClick={() => toggleFav(host.id)}
                        aria-label={favorites.has(host.id) ? "Unpin" : "Pin"}
                      >
                        {favorites.has(host.id) ? "★" : "☆"}
                      </button>
                      <button
                        type="button"
                        className={styles.nodeMain}
                        onClick={() => open(host)}
                        disabled={!moduleOn || !host.rights.connect}
                      >
                        <span
                          className={styles.dot}
                          data-status={s ?? "idle"}
                          data-reach={s ? undefined : reach[host.id]}
                          aria-hidden="true"
                        />
                        <span className={styles.nodeName}>
                          {host.name}
                          {!s && reach[host.id] ? (
                            <span className={styles.srOnly}>
                              {" "}
                              {reach[host.id] === "open"
                                ? t("connect.reach.tree.open")
                                : t("connect.reach.tree.closed")}
                            </span>
                          ) : null}
                          <small>
                            {host.username}@{host.address}
                            {host.port === 22 ? "" : `:${host.port}`}
                          </small>
                        </span>
                      </button>
                      {host.rights.manage && moduleOn ? (
                        <button
                          type="button"
                          className={styles.nodeEdit}
                          onClick={() => setDialog({ kind: "host", host })}
                          aria-label={t("connect.edit", { name: host.name })}
                          title={t("connect.edit", { name: host.name })}
                        >
                          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
                            <path d="M4 20h4L19 9l-4-4L4 16v4z" />
                          </svg>
                        </button>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ))}
          </div>

          {view?.me.isAdmin && moduleOn ? (
            <div className={styles.treeFoot}>
              <button
                type="button"
                className={styles.ghostButtonSm}
                onClick={() => setDialog({ kind: "folder" })}
              >
                + {t("connect.newFolder")}
              </button>
            </div>
          ) : null}
        </aside>

        <div className={styles.work}>
          <div className={styles.tabs} role="tablist" aria-label={t("connect.tabs")}>
            {tabs.map((tab) => {
              const name = hostsById.get(tab.hostId)?.name ?? tab.name;
              return (
                <div
                  key={tab.key}
                  className={styles.tab}
                  data-on={tab.key === activeKey || undefined}
                  data-dragover={dragOverTabKey === tab.key || undefined}
                  draggable
                  onDragStart={(e: DragEvent) => {
                    setDragTabKey(tab.key);
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  onDragOver={(e: DragEvent) => {
                    if (!dragTabKey || dragTabKey === tab.key) return;
                    e.preventDefault();
                    setDragOverTabKey(tab.key);
                  }}
                  onDragLeave={() => { if (dragOverTabKey === tab.key) setDragOverTabKey(null); }}
                  onDrop={(e: DragEvent) => {
                    e.preventDefault();
                    setDragOverTabKey(null);
                    if (!dragTabKey || dragTabKey === tab.key) return;
                    setTabs((prev) => {
                      const fromIdx = prev.findIndex((t) => t.key === dragTabKey);
                      if (fromIdx < 0) return prev;
                      const next = [...prev];
                      const [moved] = next.splice(fromIdx, 1);
                      const toIdx = next.findIndex((t) => t.key === tab.key);
                      next.splice(toIdx < 0 ? next.length : toIdx, 0, moved);
                      return next;
                    });
                    setDragTabKey(null);
                  }}
                  onDragEnd={() => { setDragTabKey(null); setDragOverTabKey(null); }}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab.key === activeKey}
                    className={styles.tabMain}
                    onClick={() => setActiveKey(tab.key)}
                  >
                    {tab.type === "files"
                      ? <span aria-hidden="true" style={{ fontSize: "0.8rem" }}>📁</span>
                      : <span className={styles.dot} data-status={status[tab.key] ?? "connecting"} aria-hidden="true" />}
                    {tab.type === "files" ? `${name} · ${t("connect.files.tab")}` : name}
                  </button>
                  <button
                    type="button"
                    className={styles.tabClose}
                    onClick={() => close(tab.key)}
                    aria-label={t("connect.closeTab", { name })}
                  >
                    ✕
                  </button>
                </div>
              );
            })}
          </div>

          <div className={styles.screen}>
            {tabs.length === 0 ? <p className={styles.pick}>{t("connect.pickHost")}</p> : null}
            <Suspense fallback={null}>
              {tabs.map((tab) => {
                const host = hostsById.get(tab.hostId);
                if (!host) return null;
                if (tab.type === "files") {
                  return (
                    <ConnectFiles
                      key={tab.key}
                      host={host}
                      active={tab.key === activeKey}
                    />
                  );
                }
                return (
                  <ConnectTerminal
                    key={tab.key}
                    host={host}
                    active={tab.key === activeKey}
                    onStatus={(s) => setTabStatus(tab.key, s)}
                    onHostKeyTrusted={() => void reload()}
                  />
                );
              })}
            </Suspense>
          </div>

          {activeHost ? (
            <div className={styles.foot}>
              <span>
                <b>{activeTab?.type === "files" ? "SFTP" : "SSH"}</b> · {activeHost.username}@{activeHost.address}
                {activeHost.port === 22 ? "" : `:${activeHost.port}`}
              </span>
              <span>
                {activeHost.credential
                  ? t("connect.foot.credential", { name: activeHost.credential.name })
                  : t("connect.foot.ask")}
              </span>
              <span>{activeHost.hostKey ? t("connect.foot.keyTrusted") : t("connect.foot.keyUnknown")}</span>
            </div>
          ) : null}
        </div>
      </section>

      {dialog?.kind === "host" && view ? (
        <ConnectHostDialog
          view={view}
          host={dialog.duplicate ? undefined : dialog.host}
          prefill={dialog.duplicate ? dialog.host : undefined}
          onClose={() => {
            setDialog(null);
            // Forgetting the host key saves at once.
            void reload();
          }}
          onSaved={(id, connect) => void saved(id, connect)}
        />
      ) : null}

      {dialog?.kind === "folder" ? (
        <FolderDialog
          folder={dialog.folder}
          hostCount={dialog.folder ? (view?.hosts.filter((h) => h.folder === dialog.folder?.id).length ?? 0) : 0}
          onClose={() => setDialog(null)}
          onSaved={() => void saved("", false)}
        />
      ) : null}

      {menu ? (
        <div
          className={scriptStyles.contextMenu}
          style={{ position: "fixed", top: Math.min(menu.y, window.innerHeight - 320), left: Math.min(menu.x, window.innerWidth - 240), zIndex: 60 }}
          onClick={(event) => event.stopPropagation()}
          role="menu"
        >
          <button
            type="button"
            className={scriptStyles.contextMenuItem}
            onClick={() => { const host = menu.host; setMenu(null); open(host); }}
            disabled={!menu.host.rights.connect}
          >
            {t("connect.menu.connect")}
          </button>
          <button
            type="button"
            className={scriptStyles.contextMenuItem}
            onClick={() => { const host = menu.host; setMenu(null); openFiles(host); }}
            disabled={!menu.host.rights.connect || !menu.host.hostKey || !menu.host.credential}
            title={!menu.host.hostKey ? t("connect.files.needKey") : !menu.host.credential ? t("connect.files.needCredential") : undefined}
          >
            {t("connect.menu.files")}
          </button>
          {menu.host.rights.manage ? (
            <button
              type="button"
              className={scriptStyles.contextMenuItem}
              onClick={() => { const host = menu.host; setMenu(null); setDialog({ kind: "host", host }); }}
            >
              {t("connect.menu.edit")}
            </button>
          ) : null}
          {canCreate ? (
            <button
              type="button"
              className={scriptStyles.contextMenuItem}
              onClick={() => { const host = menu.host; setMenu(null); setDialog({ kind: "host", host: { ...host, name: `${host.name} (2)` }, duplicate: true }); }}
            >
              {t("connect.menu.duplicate")}
            </button>
          ) : null}
          <div className={scriptStyles.contextMenuSub}>{t("connect.menu.scripts")}</div>
          {scripts.length === 0 ? (
            <div className={scriptStyles.contextMenuSub} style={{ textTransform: "none", letterSpacing: 0 }}>
              {t("connect.menu.noScripts")}
            </div>
          ) : (
            scripts.map((script) => (
              <button
                key={script.id}
                type="button"
                className={scriptStyles.contextMenuItem}
                onClick={() => { const host = menu.host; setMenu(null); setMenuRun({ script, host }); }}
              >
                {script.name}
              </button>
            ))
          )}
        </div>
      ) : null}

      {menuRun ? (
        <HostRunDialog
          script={menuRun.script}
          hosts={[menuRun.host]}
          preselect={[menuRun.host.id]}
          onClose={() => setMenuRun(null)}
          onRun={(hostIds, params) => void runFromMenu(menuRun.script, hostIds, params)}
        />
      ) : null}

      {menuResult ? (() => {
        const states = new Map(menuResult.results.map((r) => [r.hostId, {
          hostId: r.hostId,
          hostname: r.hostname,
          status: r.status,
          exitCode: r.exitCode,
          stdout: r.stdoutExcerpt,
          stderr: r.stderrExcerpt,
          durationMs: r.durationMs,
        }]));
        return (
          <Modal open title={menuResult.scriptName} onClose={() => setMenuResult(null)} variant="xwide">
            <ScriptRunPanel scriptName={menuResult.scriptName} hostStates={states} finished onClose={() => setMenuResult(null)} />
          </Modal>
        );
      })() : null}
    </div>
  );
}

function UnlockPanel({ mfa, onUnlocked }: { mfa: boolean; onUnlocked: () => void }) {
  const { t } = useI18n();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const value = code.trim();
    if (!value) return;
    setBusy(true);
    setError(null);
    try {
      await api.unlockConnect(value);
      onUnlocked();
    } catch (e) {
      setCode("");
      setError(
        e instanceof ApiError && (e.status === 401 || e.status === 403 || e.status === 428)
          ? t("connect.unlock.wrong")
          : (apiErrorText(e) ?? String(e)),
      );
      setBusy(false);
    }
  }

  return (
    <section className={styles.unlock} aria-labelledby="jc-unlock-title">
      <h2 id="jc-unlock-title" className={styles.unlockTitle}>
        {t("connect.unlock.title")}
      </h2>
      {mfa ? (
        <form className={styles.unlockForm} onSubmit={submit}>
          <p className={styles.unlockText}>{t("connect.unlock.text")}</p>
          <label className={styles.field}>
            <span className={styles.label}>{t("connect.totp.label")}</span>
            <input
              className={styles.input}
              value={code}
              onChange={(e) => setCode(e.target.value)}
              inputMode="numeric"
              autoComplete="one-time-code"
              autoFocus
            />
          </label>
          {error ? (
            <p className={styles.errorText} role="alert">
              {error}
            </p>
          ) : null}
          <div className={styles.dialogActions}>
            <button type="submit" className={styles.primaryButton} disabled={!code.trim() || busy}>
              {t("connect.unlock.submit")}
            </button>
          </div>
        </form>
      ) : (
        <div className={styles.unlockForm}>
          <p className={styles.unlockText}>{t("connect.error.mfaMissing")}</p>
          <NavLink to="/konto" className={styles.noticeLink}>
            {t("connect.security.noMfaLink")}
          </NavLink>
        </div>
      )}
    </section>
  );
}

function FolderDialog({
  folder,
  hostCount,
  onClose,
  onSaved,
}: {
  folder?: ConnectFolder;
  hostCount: number;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(folder?.name ?? "");
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await action();
      onSaved();
    } catch (e) {
      setError(apiErrorText(e) ?? String(e));
      setBusy(false);
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return;
    void run(() =>
      folder
        ? api.updateConnectFolder(folder.id, { name: trimmed, grants: folder.grants ?? [] })
        : api.createConnectFolder({ name: trimmed }),
    );
  }

  const errorLine = error ? (
    <p className={styles.errorText} role="alert">
      {error}
    </p>
  ) : null;

  if (folder && confirming) {
    return (
      <Modal open onClose={onClose} title={t("connect.rights.deleteFolderTitle")}>
        <div className={styles.folderForm}>
          <p>{t("connect.rights.deleteFolderBody", { name: folder.name })}</p>
          {errorLine}
          <div className={styles.dialogActions}>
            <button type="button" className={styles.ghostButton} onClick={() => setConfirming(false)} autoFocus>
              {t("connect.cancel")}
            </button>
            <button
              type="button"
              className={styles.dangerButton}
              disabled={busy}
              onClick={() => void run(() => api.deleteConnectFolder(folder.id))}
            >
              {t("connect.rights.deleteFolder")}
            </button>
          </div>
        </div>
      </Modal>
    );
  }

  return (
    <Modal open onClose={onClose} title={folder ? t("connect.folder.editTitle") : t("connect.folder.title")}>
      <form className={styles.folderForm} onSubmit={submit}>
        <label className={styles.field}>
          <span className={styles.label}>{t("connect.folder.name")}</span>
          <input className={styles.input} value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        </label>
        {folder && hostCount > 0 ? <p className={styles.hint}>{t("connect.folder.notEmpty", { count: hostCount })}</p> : null}
        {errorLine}
        <div className={styles.dialogActions}>
          {folder ? (
            <button
              type="button"
              className={`${styles.dangerButton} ${styles.pushLeft}`}
              disabled={busy || hostCount > 0}
              onClick={() => setConfirming(true)}
            >
              {t("connect.rights.deleteFolder")}
            </button>
          ) : null}
          <button type="button" className={styles.ghostButton} onClick={onClose}>
            {t("connect.cancel")}
          </button>
          <button
            type="submit"
            className={styles.primaryButton}
            disabled={!name.trim() || busy || (!!folder && name.trim() === folder.name)}
          >
            {folder ? t("connect.folder.save") : t("connect.folder.create")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
