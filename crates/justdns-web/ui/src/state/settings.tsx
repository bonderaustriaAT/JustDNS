import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import {
  api,
  DEFAULT_MODULES,
  DEFAULT_NOTIFICATIONS,
  DEFAULT_PORTAL,
  DEFAULT_REPORT_SETTINGS,
  type BlockResponse,
  type CustomTransport,
  type CustomUpstream,
  type NotificationSettings,
  type ServerSettings,
  type SpeedProfile,
  type UpstreamMode,
  type WebhookFormat,
} from "../lib/api";
import { askRestartCheck } from "../lib/restartSignal";

export type {
  BlockResponse,
  CustomTransport,
  CustomUpstream,
  NotificationSettings,
  SpeedProfile,
  UpstreamMode,
  WebhookFormat,
};

/// The full settings the UI works with: the server-persisted fields plus
/// `expertMode`, a per-browser preference about what the UI reveals that the
/// server has no reason to know about.
export interface Settings extends ServerSettings {
  expertMode: boolean;
}

/// Server defaults, mirroring the Rust `Settings::default`. Shown until the
/// first load returns. Never written back to the server.
const SERVER_DEFAULTS: ServerSettings = {
  safeSearch: false,
  uncloakCname: true,
  upstreamMode: "racing",
  encryptUpstream: true,
  speedProfile: "balanced",
  customUpstreamsEnabled: false,
  customUpstreams: [],
  recursiveEnabled: false,
  recursiveFallback: false,
  ipv6: false,
  queryLog: true,
  logRetentionDays: 7,
  instanceName: "JustDNS",
  blockResponse: "null-ip",
  blockTtlSecs: 10,
  activeWindowSecs: 300,
  timezone: "UTC",
  requireMfa: false,
  reports: DEFAULT_REPORT_SETTINGS,
  portal: DEFAULT_PORTAL,
  notifications: DEFAULT_NOTIFICATIONS,
  metricsToken: "",
  modules: DEFAULT_MODULES,
  privateClientsOnly: false,
  listenIpv6: false,
  cacheSizeMb: 64,
};

const EXPERT_KEY = "justdns.expertMode";
const SAVE_DEBOUNCE_MS = 400;
/// Server snapshot older than this: re-fetch before a save.
const STALE_MS = 5000;
const LOAD_RETRY_MS = 5000;
/// Retry gap after a failed save.
const SAVE_RETRY_MS = 3000;

export type SaveState = "idle" | "saving" | "failed";

type ServerKey = keyof ServerSettings;

function loadExpertMode(): boolean {
  try {
    return localStorage.getItem(EXPERT_KEY) === "true";
  } catch {
    return false;
  }
}

interface SettingsContextValue {
  settings: Settings;
  /// False until the first server load succeeded. Saving waits for it.
  loaded: boolean;
  update: <K extends keyof Settings>(key: K, value: Settings[K]) => void;
  /// Last server-confirmed values (defaults before the first load).
  saved: ServerSettings;
  /// "failed": last save did not reach the server, queued keys retry.
  saveState: SaveState;
  /// Saves queued keys at once, resolves whether that save succeeded.
  flushNow: () => Promise<boolean>;
}

const SettingsContext = createContext<SettingsContextValue | null>(null);

export function SettingsProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings>(() => ({
    ...SERVER_DEFAULTS,
    expertMode: loadExpertMode(),
  }));
  const [loaded, setLoaded] = useState(false);
  const [saved, setSaved] = useState<ServerSettings>(SERVER_DEFAULTS);
  const [saveState, setSaveState] = useState<SaveState>("idle");

  // Last full server object (load or save response), incl. fields the UI type
  // does not model. A save PUTs it whole with only the changed keys replaced.
  const lastServer = useRef<ServerSettings | null>(null);
  const lastServerAt = useRef(0);
  // Keys changed here and not yet saved.
  const dirty = useRef(new Map<ServerKey, unknown>());
  const saveTimer = useRef<number | undefined>(undefined);
  const saving = useRef(false);
  const inflight = useRef<Promise<boolean> | null>(null);

  // Fresh server object into the UI, unsaved local edits stay on top.
  const adopt = useCallback((server: ServerSettings) => {
    lastServer.current = server;
    lastServerAt.current = Date.now();
    setSaved(server);
    const pending = Object.fromEntries(dirty.current) as Partial<ServerSettings>;
    setSettings((prev) => ({ ...prev, ...server, ...pending }));
    setLoaded(true);
  }, []);

  const fetchServer = useCallback(
    async (signal?: AbortSignal) => {
      const server = await api.settings(signal);
      adopt(server);
      return server;
    },
    [adopt],
  );

  const scheduleRef = useRef<(delay?: number) => void>(() => {});

  const flush = useCallback((): Promise<boolean> => {
    if (inflight.current) return inflight.current;
    if (dirty.current.size === 0) return Promise.resolve(true);
    const run = (async () => {
      saving.current = true;
      setSaveState("saving");
      let ok = false;
      try {
        let base = lastServer.current;
        if (!base || Date.now() - lastServerAt.current > STALE_MS) {
          try {
            base = await fetchServer();
          } catch {
            // No full server object: never write defaults. Retry later.
            base = null;
          }
        }
        if (base) {
          const sent = new Map(dirty.current);
          dirty.current.clear();
          const body = { ...base, ...Object.fromEntries(sent) } as ServerSettings;
          try {
            adopt(await api.saveSettings(body));
            ok = true;
            askRestartCheck();
          } catch {
            // Optimistic UI stays; re-queue keys not changed again meanwhile.
            for (const [key, value] of sent) {
              if (!dirty.current.has(key)) dirty.current.set(key, value);
            }
          }
        }
      } finally {
        saving.current = false;
        inflight.current = null;
      }
      setSaveState(ok ? "idle" : "failed");
      // Edits made meanwhile, or failed keys.
      if (dirty.current.size > 0) scheduleRef.current(ok ? SAVE_DEBOUNCE_MS : SAVE_RETRY_MS);
      return ok;
    })();
    inflight.current = run;
    return run;
  }, [adopt, fetchServer]);

  scheduleRef.current = (delay = SAVE_DEBOUNCE_MS) => {
    if (saveTimer.current !== undefined) window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      saveTimer.current = undefined;
      void flush();
    }, delay);
  };

  const flushNow = useCallback(async (): Promise<boolean> => {
    // Let a running save finish, then send what is left.
    if (inflight.current) await inflight.current;
    if (saveTimer.current !== undefined) {
      window.clearTimeout(saveTimer.current);
      saveTimer.current = undefined;
    }
    if (!lastServer.current) {
      try {
        await fetchServer();
      } catch {
        setSaveState("failed");
        return false;
      }
    }
    return flush();
  }, [flush, fetchServer]);

  // First load (retried until it succeeds), refresh on focus/visibility.
  useEffect(() => {
    const controller = new AbortController();
    let retry: number | undefined;
    const load = () => {
      fetchServer(controller.signal)
        .then(() => {
          if (dirty.current.size > 0) scheduleRef.current();
        })
        .catch(() => {
          if (controller.signal.aborted || lastServer.current) return;
          retry = window.setTimeout(load, LOAD_RETRY_MS);
        });
    };
    load();
    const onFocus = () => {
      if (document.visibilityState === "hidden" || saving.current) return;
      if (!lastServer.current || Date.now() - lastServerAt.current < 1000) return;
      fetchServer(controller.signal).catch(() => {
        // Keep the last snapshot; a save re-fetches anyway.
      });
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onFocus);
    return () => {
      controller.abort();
      if (retry !== undefined) window.clearTimeout(retry);
      if (saveTimer.current !== undefined) window.clearTimeout(saveTimer.current);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onFocus);
    };
  }, [fetchServer]);

  const update = useCallback<SettingsContextValue["update"]>((key, value) => {
    if (key === "expertMode") {
      try {
        localStorage.setItem(EXPERT_KEY, value ? "true" : "false");
      } catch {
        // A browser that refuses storage still gets a working session.
      }
    } else {
      dirty.current.set(key as ServerKey, value);
      // Before the first load nothing is written; the load schedules it.
      if (lastServer.current) scheduleRef.current();
    }
    setSettings((prev) => ({ ...prev, [key]: value }));
  }, []);

  const value = useMemo(
    () => ({ settings, loaded, update, saved, saveState, flushNow }),
    [settings, loaded, update, saved, saveState, flushNow],
  );

  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}

export function useSettings(): SettingsContextValue {
  const ctx = useContext(SettingsContext);
  if (!ctx) throw new Error("useSettings must be used within SettingsProvider");
  return ctx;
}
