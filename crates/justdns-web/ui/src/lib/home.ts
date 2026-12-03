// JustHome helpers: availability, cached catalogues, status polling, validation
// and client-side image processing.

import { useEffect, useState } from "react";

import {
  api,
  ApiError,
  type HomeColor,
  type HomeIcon,
  type HomePortal,
  type HomeStatusView,
  type HomeSymbol,
} from "./api";
import type { HomeBrand } from "./homeBrands";
import type { MessageKey } from "./messages";

export const HOME_COLORS: HomeColor[] = ["green", "blue", "violet", "amber", "rose", "slate"];

export const HOME_COLOR_KEYS: Record<HomeColor, MessageKey> = {
  green: "home.color.green",
  blue: "home.color.blue",
  violet: "home.color.violet",
  amber: "home.color.amber",
  rose: "home.color.rose",
  slate: "home.color.slate",
};

export const HOME_LIMITS = {
  portals: 20,
  sections: 20,
  entries: 200,
  title: 80,
  description: 160,
  url: 2048,
  brandPath: 4096,
  emojiBytes: 16,
  imageBytes: 48 * 1024,
  imageSize: 96,
} as const;

export const STATUS_POLL_MS = 30000;

// --- Availability (beta builds only) ---

let available: boolean | null = null;
let availableLoad: Promise<boolean> | null = null;

function loadAvailable(): Promise<boolean> {
  if (available !== null) return Promise.resolve(available);
  if (!availableLoad) {
    availableLoad = api
      .home()
      .then((view) => {
        available = view.available === true;
        return available;
      })
      .catch((error: unknown) => {
        availableLoad = null;
        // Older server without the endpoint.
        if (error instanceof ApiError && (error.status === 404 || error.status === 405)) {
          available = false;
        }
        return false;
      });
  }
  return availableLoad;
}

/** Update the cached flag from a fresh `GET /api/home`. */
export function noteHomeAvailable(value: boolean) {
  available = value;
}

/** Whether this build has JustHome. Null while unknown. */
export function useJustHomeAvailable(): boolean | null {
  const [value, setValue] = useState<boolean | null>(available);
  useEffect(() => {
    if (available !== null) {
      setValue(available);
      return;
    }
    let live = true;
    void loadAvailable().then((next) => {
      if (live) setValue(next);
    });
    return () => {
      live = false;
    };
  }, []);
  return value;
}

// --- Built-in symbols ---

let symbols: HomeSymbol[] | null = null;
let symbolsLoad: Promise<HomeSymbol[]> | null = null;

function loadSymbols(): Promise<HomeSymbol[]> {
  if (symbols) return Promise.resolve(symbols);
  if (!symbolsLoad) {
    symbolsLoad = api
      .homeIcons()
      .then((list) => {
        symbols = list;
        return list;
      })
      .catch(() => {
        symbolsLoad = null;
        return [];
      });
  }
  return symbolsLoad;
}

export function useHomeSymbols(): HomeSymbol[] {
  const [list, setList] = useState<HomeSymbol[]>(symbols ?? []);
  useEffect(() => {
    let live = true;
    void loadSymbols().then((next) => {
      if (live) setList(next);
    });
    return () => {
      live = false;
    };
  }, []);
  return list;
}

// --- Brand logos (lazy chunk) ---

let brandsLoad: Promise<HomeBrand[]> | null = null;

export function loadBrands(): Promise<HomeBrand[]> {
  if (!brandsLoad) {
    brandsLoad = import("./homeBrands")
      .then((mod) => mod.HOME_BRANDS)
      .catch((error: unknown) => {
        brandsLoad = null;
        throw error;
      });
  }
  return brandsLoad;
}

function squash(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]/g, "");
}

/** A brand whose slug or title matches the service name or the first host label. */
export function matchBrand(brands: HomeBrand[], name: string, url: string): HomeBrand | null {
  const keys = new Set<string>();
  const byName = squash(name);
  if (byName) keys.add(byName);
  const host = hostOf(url);
  const label = squash(host.split(".")[0] ?? "");
  if (label) keys.add(label);
  for (const brand of brands) {
    if (keys.has(brand.slug) || keys.has(squash(brand.title))) return brand;
  }
  return null;
}

// --- Status polling ---

/** Reachability per entry id, polled every 30 s while mounted. */
export function useHomeStatus(active = true): HomeStatusView["entries"] {
  const [entries, setEntries] = useState<HomeStatusView["entries"]>({});
  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    const refresh = () => {
      api
        .homeStatus(controller.signal)
        .then((view) => setEntries(view.entries ?? {}))
        .catch(() => {
          // Keep the last known state.
        });
    };
    refresh();
    const timer = window.setInterval(refresh, STATUS_POLL_MS);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [active]);
  return entries;
}

// --- Small helpers ---

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url.replace(/^https?:\/\//i, "").split("/")[0] ?? "";
  }
}

export function portalUrl(host: string): string {
  return `http://${host}`;
}

let localCounter = 0;

/** Client-side id for a new section or entry, sent as "" on save. */
export function localId(): string {
  localCounter += 1;
  return `new-${Date.now().toString(36)}-${localCounter}`;
}

export function isLocalId(id: string): boolean {
  return id === "" || id.startsWith("new-");
}

/** The portal as the server expects it: new ids blank. */
export function toWire(portal: HomePortal): HomePortal {
  return {
    ...portal,
    sections: portal.sections.map((section) => ({
      ...section,
      id: isLocalId(section.id) ? "" : section.id,
      entries: section.entries.map((entry) => ({
        ...entry,
        id: isLocalId(entry.id) ? "" : entry.id,
      })),
    })),
  };
}

export function firstLetters(title: string): string {
  const letter = Array.from(title.trim())[0] ?? "?";
  return letter.toUpperCase();
}

export function defaultIcon(title: string, color: HomeColor = "green"): HomeIcon {
  return { kind: "letter", name: "", value: firstLetters(title), color };
}

export function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function entryCount(portal: HomePortal): number {
  return portal.sections.reduce((sum, section) => sum + section.entries.length, 0);
}

// --- Validation (mirrors the server limits) ---

const LABEL = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/;

export function normalizeHost(host: string): string {
  return host.trim().toLowerCase().replace(/\.$/, "");
}

export function isValidHost(host: string): boolean {
  if (host.length === 0 || host.length > 253) return false;
  return host.split(".").every((label) => LABEL.test(label));
}

export function isValidUrl(url: string): boolean {
  if (url.length > HOME_LIMITS.url) return false;
  if (!/^https?:\/\/\S+$/i.test(url)) return false;
  try {
    return new URL(url).host !== "";
  } catch {
    return false;
  }
}

export function iconProblem(icon: HomeIcon): MessageKey | null {
  switch (icon.kind) {
    case "symbol":
      return icon.name ? null : "home.err.icon";
    case "brand":
      return icon.value && icon.value.length <= HOME_LIMITS.brandPath ? null : "home.err.icon";
    case "emoji":
      return icon.value && utf8Length(icon.value) <= HOME_LIMITS.emojiBytes
        ? null
        : "home.err.emoji";
    case "letter": {
      const count = Array.from(icon.value.trim()).length;
      return count >= 1 && count <= 2 ? null : "home.err.letter";
    }
    case "image":
      return icon.value.startsWith("data:image/png;base64,") &&
        icon.value.length <= HOME_LIMITS.imageBytes
        ? null
        : "home.err.image";
    default:
      return "home.err.icon";
  }
}

export type PortalField = "name" | "host" | "sections" | "entries";
export type EntryField = "title" | "url" | "description" | "icon";

export interface PortalProblems {
  portal: Partial<Record<PortalField, MessageKey>>;
  sections: Record<string, MessageKey>;
  entries: Record<string, Partial<Record<EntryField, MessageKey>>>;
  count: number;
}

export function hostProblem(host: string, others: HomePortal[], selfId?: string): MessageKey | null {
  if (!host) return "home.err.hostEmpty";
  if (!isValidHost(host)) return "home.err.host";
  if (others.some((other) => other.id !== selfId && normalizeHost(other.host) === host)) {
    return "home.err.hostTaken";
  }
  return null;
}

export function validatePortal(portal: HomePortal, others: HomePortal[]): PortalProblems {
  const out: PortalProblems = { portal: {}, sections: {}, entries: {}, count: 0 };
  const name = portal.name.trim();
  if (!name) out.portal.name = "home.err.nameEmpty";
  else if (Array.from(name).length > HOME_LIMITS.title) out.portal.name = "home.err.titleLong";
  const host = hostProblem(normalizeHost(portal.host), others, portal.id);
  if (host) out.portal.host = host;
  if (portal.sections.length > HOME_LIMITS.sections) out.portal.sections = "home.err.tooManySections";
  if (entryCount(portal) > HOME_LIMITS.entries) out.portal.entries = "home.err.tooManyEntries";
  out.count += Object.keys(out.portal).length;

  for (const section of portal.sections) {
    if (Array.from(section.title).length > HOME_LIMITS.title) {
      out.sections[section.id] = "home.err.titleLong";
      out.count += 1;
    }
    for (const entry of section.entries) {
      const issues: Partial<Record<EntryField, MessageKey>> = {};
      const title = entry.title.trim();
      if (!title) issues.title = "home.err.titleEmpty";
      else if (Array.from(title).length > HOME_LIMITS.title) issues.title = "home.err.titleLong";
      if (!isValidUrl(entry.url.trim())) issues.url = "home.err.url";
      if (Array.from(entry.description).length > HOME_LIMITS.description) {
        issues.description = "home.err.descLong";
      }
      const icon = iconProblem(entry.icon);
      if (icon) issues.icon = icon;
      const n = Object.keys(issues).length;
      if (n > 0) {
        out.entries[entry.id] = issues;
        out.count += n;
      }
    }
  }
  return out;
}

// --- Image upload ---

export const IMAGE_ACCEPT = "image/png,image/jpeg,image/webp,image/svg+xml";

/** Draw the file into a 96x96 canvas (contain) and export PNG. Rejects with a
 *  message key. */
export function imageToDataUrl(file: File): Promise<string> {
  const allowed = IMAGE_ACCEPT.split(",");
  if (!allowed.includes(file.type)) return Promise.reject("home.icon.imageType" as MessageKey);
  return new Promise((resolve, reject) => {
    const objectUrl = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const size = HOME_LIMITS.imageSize;
      const canvas = document.createElement("canvas");
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext("2d");
      const w = img.naturalWidth || size;
      const h = img.naturalHeight || size;
      if (!ctx) {
        URL.revokeObjectURL(objectUrl);
        reject("home.icon.imageFailed" as MessageKey);
        return;
      }
      const scale = Math.min(size / w, size / h);
      const dw = w * scale;
      const dh = h * scale;
      ctx.drawImage(img, (size - dw) / 2, (size - dh) / 2, dw, dh);
      URL.revokeObjectURL(objectUrl);
      const data = canvas.toDataURL("image/png");
      if (data.length > HOME_LIMITS.imageBytes) reject("home.icon.imageTooBig" as MessageKey);
      else resolve(data);
    };
    img.onerror = () => {
      URL.revokeObjectURL(objectUrl);
      reject("home.icon.imageFailed" as MessageKey);
    };
    img.src = objectUrl;
  });
}

/** Suggestion for the server address: the dashboard host when it is an IPv4 literal. */
export function suggestedIpv4(): string {
  const host = window.location.hostname;
  return /^(\d{1,3})(\.\d{1,3}){3}$/.test(host) ? host : "";
}
