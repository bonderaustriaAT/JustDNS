// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

/** Periodic SW update check, so long-open tabs pick up new releases. */
const CHECK_MS = 60 * 60 * 1000;
/** Max wait for a found SW to activate before reloading anyway. */
const ACTIVATE_WAIT_MS = 8000;

async function registration(): Promise<ServiceWorkerRegistration | undefined> {
  if (!("serviceWorker" in navigator)) return undefined;
  try {
    return await navigator.serviceWorker.getRegistration();
  } catch {
    return undefined;
  }
}

/** Ask the browser to re-fetch the SW script now. */
export async function checkForAppUpdate(): Promise<void> {
  const reg = await registration();
  try {
    await reg?.update();
  } catch {
    // Offline or backend restarting: next check retries.
  }
}

function waitActivated(worker: ServiceWorker): Promise<void> {
  return new Promise((resolve) => {
    if (worker.state === "activated") return resolve();
    const timer = window.setTimeout(resolve, ACTIVATE_WAIT_MS);
    worker.addEventListener("statechange", () => {
      if (worker.state === "activated" || worker.state === "redundant") {
        window.clearTimeout(timer);
        resolve();
      }
    });
  });
}

/** After a server update: fetch the new SW, let it take over, reload. */
export async function reloadToNewVersion(): Promise<void> {
  await checkForAppUpdate();
  const reg = await registration();
  const pending = reg?.installing ?? reg?.waiting;
  if (pending) await waitActivated(pending);
  window.location.reload();
}

/** Start the hourly check (once per page). */
export function startPeriodicAppUpdateCheck(): void {
  window.setInterval(() => void checkForAppUpdate(), CHECK_MS);
}
