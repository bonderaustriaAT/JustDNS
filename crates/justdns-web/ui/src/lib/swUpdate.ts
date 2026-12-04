// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

/** Release detection: compare the bundle this page runs with the one the
 *  server now ships; on a change wipe service worker + caches and reload once.
 *  No Shift+F5 needed after an update. */

const CHECK_MS = 5 * 60 * 1000;
/** Min gap between focus-triggered checks. */
const FOCUS_GAP_MS = 30 * 1000;
/** Max wait for the backend to answer again after an update. */
const RETURN_WAIT_MS = 5 * 60 * 1000;
const RESET_KEY = "justdns.resetFor";

const ENTRY = /<script[^>]+type="module"[^>]+src="([^"]*\/assets\/[^"]+)"/;

/** Entry bundle of the running page, `null` in dev (no hashed bundle). */
function runningEntry(): string | null {
  const el = document.querySelector<HTMLScriptElement>('script[type="module"][src*="/assets/"]');
  return el ? new URL(el.src, location.href).pathname : null;
}

const RUNNING = runningEntry();

/** Pages with unsaved edits, see `holdAppUpdate`. */
const holds = new Set<string>();

/** Hold back the automatic reload while `id` has unsaved edits. */
export function holdAppUpdate(id: string, on: boolean): void {
  if (on) holds.add(id);
  else holds.delete(id);
}

/** Typing, open dialog or unsaved edits: reload later. */
function userBusy(): boolean {
  if (holds.size > 0 || document.querySelector('[aria-modal="true"]')) return true;
  const el = document.activeElement;
  if (el instanceof HTMLTextAreaElement || (el instanceof HTMLElement && el.isContentEditable)) return true;
  return el instanceof HTMLInputElement && !["checkbox", "radio", "button", "submit", "range"].includes(el.type);
}

/** Entry bundle the server ships now, bypassing SW precache and HTTP cache. */
async function serverEntry(): Promise<string | null> {
  try {
    const res = await fetch(`/index.html?fresh=${Date.now()}`, { cache: "no-store" });
    if (!res.ok) return null;
    const match = ENTRY.exec(await res.text());
    return match ? new URL(match[1], location.href).pathname : null;
  } catch {
    return null;
  }
}

/** Drop every service worker and cache of this origin, then load fresh. */
async function hardReload(target: string | null): Promise<void> {
  try {
    if (target) sessionStorage.setItem(RESET_KEY, target);
  } catch {
    // no storage: reload anyway
  }
  try {
    const regs = (await navigator.serviceWorker?.getRegistrations()) ?? [];
    await Promise.all(regs.map((reg) => reg.unregister()));
  } catch {
    // no SW support
  }
  try {
    if ("caches" in window) {
      const keys = await caches.keys();
      await Promise.all(keys.map((key) => caches.delete(key)));
    }
  } catch {
    // caches unavailable
  }
  location.reload();
}

/** Reload when the server ships a different bundle. Loop guard: one reset per target. */
export async function checkForAppUpdate(): Promise<boolean> {
  if (!RUNNING) return false;
  const shipped = await serverEntry();
  if (!shipped || shipped === RUNNING) return false;
  let tried: string | null = null;
  try {
    tried = sessionStorage.getItem(RESET_KEY);
  } catch {
    // ignore
  }
  if (tried === shipped || userBusy()) return false;
  await hardReload(shipped);
  return true;
}

/** After an in-app update: wait until the server answers with the new bundle, then reload. */
export async function reloadToNewVersion(): Promise<void> {
  const until = Date.now() + RETURN_WAIT_MS;
  while (Date.now() < until) {
    const shipped = await serverEntry();
    if (shipped && shipped !== RUNNING) return hardReload(shipped);
    await new Promise((resolve) => window.setTimeout(resolve, 3000));
  }
  await hardReload(null);
}

/** Checks on start, on return to the tab and every few minutes (once per page). */
export function startPeriodicAppUpdateCheck(): void {
  if (!RUNNING) return;
  try {
    // Fresh page on the target bundle: clear the guard.
    if (sessionStorage.getItem(RESET_KEY) === RUNNING) sessionStorage.removeItem(RESET_KEY);
  } catch {
    // ignore
  }
  let last = 0;
  const run = () => {
    last = Date.now();
    void checkForAppUpdate();
  };
  window.setTimeout(run, 3000);
  window.setInterval(run, CHECK_MS);
  const onReturn = () => {
    if (document.visibilityState === "visible" && Date.now() - last > FOCUS_GAP_MS) run();
  };
  document.addEventListener("visibilitychange", onReturn);
  window.addEventListener("focus", onReturn);
  // New SW took control (autoUpdate): reload once onto it.
  let reloaded = false;
  const hadController = !!navigator.serviceWorker?.controller;
  navigator.serviceWorker?.addEventListener("controllerchange", () => {
    if (reloaded || !hadController) return;
    reloaded = true;
    location.reload();
  });
}
