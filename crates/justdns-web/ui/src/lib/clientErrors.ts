// Browser errors sent to the server journal (area "ui"): uncaught errors,
// unhandled promise rejections, render crashes and API answers >= 500.

export type ClientErrorKind = "error" | "rejection" | "render" | "api";

interface ClientError {
  kind: ClientErrorKind;
  message: string;
  page?: string;
  source?: string;
  stack?: string;
  status?: number;
  atMs: number;
}

const ENDPOINT = "/api/diag/client-errors";
/** Kept in the browser at most. */
const MAX_QUEUE = 100;
/** Per request (server limit). */
const MAX_BATCH = 20;
const FLUSH_DELAY_MS = 3000;
/** Same error again within this time is dropped. */
const DEDUP_MS = 10_000;

const queue: ClientError[] = [];
const lastSeen = new Map<string, number>();
let timer: number | undefined;
let installed = false;

function clip(value: string | undefined, max: number): string | undefined {
  if (!value) return undefined;
  return value.length > max ? `${value.slice(0, max)}...` : value;
}

export function reportClientError(
  kind: ClientErrorKind,
  message: string,
  extra: { source?: string; stack?: string; status?: number } = {},
): void {
  const text = message.trim() || "unknown error";
  const page = window.location.pathname;
  const key = `${kind}|${page}|${text}`;
  const now = Date.now();
  if (now - (lastSeen.get(key) ?? 0) < DEDUP_MS) return;
  lastSeen.set(key, now);
  if (lastSeen.size > 200) lastSeen.clear();
  if (queue.length >= MAX_QUEUE) queue.shift();
  queue.push({
    kind,
    message: clip(text, 500)!,
    page,
    source: clip(extra.source, 200),
    stack: clip(extra.stack, 1000),
    status: extra.status,
    atMs: now,
  });
  schedule();
}

function schedule(): void {
  if (timer !== undefined) return;
  timer = window.setTimeout(() => {
    timer = undefined;
    void flush();
  }, FLUSH_DELAY_MS);
}

/** `leaving`: page unloads, keepalive (64 KB budget, smaller batch). */
async function flush(leaving = false): Promise<void> {
  if (queue.length === 0) return;
  const batch = queue.splice(0, leaving ? 8 : MAX_BATCH);
  try {
    const response = await fetch(ENDPOINT, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ errors: batch }),
      keepalive: leaving,
    });
    // Not signed in or throttled: drop, never loop.
    if (!response.ok) return;
  } catch {
    return;
  }
  if (queue.length > 0) schedule();
}

/** API answer worth reporting: server errors only. */
export function reportApiFailure(path: string, status: number): void {
  // 502/503/504: proxy or restart (update), not a JustDNS error.
  if (status < 500 || status === 502 || status === 503 || status === 504) return;
  if (path.startsWith(ENDPOINT)) return;
  reportClientError("api", `${path.split("?")[0]} answered ${status}`, { status });
}

export function installClientErrorHandlers(): void {
  if (installed) return;
  installed = true;
  window.addEventListener("error", (event) => {
    // Resource load errors carry no message.
    if (!event.message) return;
    const source = event.filename
      ? `${event.filename.replace(window.location.origin, "")}:${event.lineno}:${event.colno}`
      : undefined;
    const stack = event.error instanceof Error ? event.error.stack : undefined;
    reportClientError("error", event.message, { source, stack });
  });
  window.addEventListener("unhandledrejection", (event) => {
    const reason: unknown = event.reason;
    if (
      reason instanceof DOMException &&
      (reason.name === "AbortError" || reason.name === "TimeoutError")
    )
      return;
    const message =
      reason instanceof Error ? `${reason.name}: ${reason.message}` : String(reason);
    const stack = reason instanceof Error ? reason.stack : undefined;
    reportClientError("rejection", message, { stack });
  });
  window.addEventListener("pagehide", () => void flush(true));
}
