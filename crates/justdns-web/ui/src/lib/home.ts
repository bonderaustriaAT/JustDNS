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
  type UserInfo,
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

// --- Availability (older servers have no JustHome) ---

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

// --- Users for login portals ---

/** Dashboard users, "unavailable" when the list may not be read. */
export function useUserList(active: boolean): UserInfo[] | "unavailable" | null {
  const [list, setList] = useState<UserInfo[] | "unavailable" | null>(null);
  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    api
      .users(controller.signal)
      .then((users) => setList([...users].sort((a, b) => a.username.localeCompare(b.username))))
      .catch(() => {
        if (!controller.signal.aborted) setList("unavailable");
      });
    return () => controller.abort();
  }, [active]);
  return list;
}

// --- Small helpers ---

export function hostOf(url: string): string {
  const value = url.trim();
  if (!value) return "";
  const full = /^[a-z][a-z0-9+.-]*:\/\//i.test(value) ? value : `http://${value}`;
  try {
    return new URL(full).host;
  } catch {
    return value.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").split("/")[0] ?? "";
  }
}

/** A readable name from a link: "nas.lan:5000" -> "Nas". IPs stay as they are. */
export function titleFromUrl(url: string): string {
  const host = hostOf(url).replace(/:\d+$/, "");
  if (!host) return "";
  if (/^[\d.]+$/.test(host) || host.includes(":")) return host;
  const label = host.split(".")[0] ?? "";
  return label ? label.charAt(0).toUpperCase() + label.slice(1) : "";
}

// Keyword -> built-in symbol id, for links without a brand logo.
const SYMBOL_HINTS: Array<[RegExp, string]> = [
  [/nas|storage|files?|datei|cloud|drive|share|smb/, "folder"],
  [/router|fritz|unifi|gateway|switch|opnsense|pfsense|firewall/, "router"],
  [/cam|nvr|kamera|frigate|surveillance/, "camera"],
  [/print|drucker|scan/, "printer"],
  [/film|movie|serie|plex|emby|kodi|video|stream/, "film"],
  [/tv|media/, "tv"],
  [/music|musik|audio|spotify|navidrome|radio/, "music"],
  [/photo|foto|bild|gallery|immich|image/, "image"],
  [/mail|post/, "mail"],
  [/vault|pass|key|auth|sso/, "key"],
  [/vpn|guard|shield|security/, "shield"],
  [/cert|ssl|tls|acme/, "cert"],
  [/home|haus|assistant|smart|iot/, "home"],
  [/stat|monitor|grafana|chart|metric|uptime/, "chart"],
  [/book|wiki|doc|recipe|rezept|notes?/, "book"],
  [/game|spiel|steam/, "game"],
  [/proxmox|pve|server|host|docker|portainer|vm/, "server"],
];

export function guessSymbol(title: string, url: string, known: HomeSymbol[]): string | null {
  const text = `${title} ${hostOf(url)}`.toLowerCase();
  for (const [pattern, id] of SYMBOL_HINTS) {
    if (pattern.test(text) && (known.length === 0 || known.some((s) => s.id === id))) return id;
  }
  return null;
}

/** Best default icon: brand logo, else a fitting symbol, else the first letter. */
export async function smartIcon(
  title: string,
  url: string,
  known: HomeSymbol[],
  color: HomeColor = "green",
): Promise<HomeIcon> {
  const brands = await loadBrands().catch(() => [] as HomeBrand[]);
  const brand = matchBrand(brands, title, url);
  if (brand) return { kind: "brand", name: brand.slug, value: brand.path, color };
  const symbol = guessSymbol(title, url, known);
  if (symbol) return { kind: "symbol", name: symbol, value: "", color };
  return defaultIcon(title || hostOf(url), color);
}

/** Fixed zone of every portal address. */
export const PORTAL_DOMAIN = ".justdns";

/** Name part of a portal address while typing: a to z, 0 to 9 and -. */
export function cleanLabel(text: string): string {
  let out = "";
  for (const char of text.toLowerCase()) {
    const mapped =
      char === "ä" ? "ae" : char === "ö" ? "oe" : char === "ü" ? "ue" : char === "ß" ? "ss" : null;
    if (mapped) out += mapped;
    else if (/^[a-z0-9]$/.test(char)) out += char;
    else if (out && !out.endsWith("-")) out += "-";
  }
  return out.slice(0, 63);
}

/** Name part of `label.justdns`. */
export function hostLabel(host: string): string {
  return host.endsWith(PORTAL_DOMAIN) ? host.slice(0, -PORTAL_DOMAIN.length) : host;
}

/** Address the server will assign (mirrors auto_host in home.rs). */
export function predictHost(name: string, portals: HomePortal[]): string {
  const taken = (host: string) => portals.some((portal) => portal.host === host);
  if (!taken(`home${PORTAL_DOMAIN}`)) return `home${PORTAL_DOMAIN}`;
  const slug = cleanLabel(name.trim()).slice(0, 40).replace(/^-+|-+$/g, "") || "portal";
  let host = `${slug}${PORTAL_DOMAIN}`;
  for (let n = 2; taken(host); n += 1) host = `${slug}-${n}${PORTAL_DOMAIN}`;
  return host;
}

/** Copy text, also on plain HTTP where navigator.clipboard is missing. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall through.
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  let ok = false;
  try {
    ok = document.execCommand("copy");
  } catch {
    ok = false;
  }
  area.remove();
  return ok;
}

export function portalUrl(host: string, tls = false): string {
  return `${tls ? "https" : "http"}://${host}`;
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
/** The glass designer of one portal (served by the API, admins only). */
export function designerUrl(id: string): string {
  return `/api/home/portals/${encodeURIComponent(id)}/designer`;
}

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

/** Problem with an entry link. A missing scheme is fine: the server adds http://. */
export function urlProblem(url: string): MessageKey | null {
  const value = url.trim();
  if (!value) return "home.err.urlEmpty";
  if (/\s/.test(value)) return "home.err.urlSpace";
  if (value.length > HOME_LIMITS.url) return "home.err.urlLong";
  if (/^https?:\/\//i.test(value)) return null;
  // Like the server: "host:port" is fine, any other "word:" is a foreign scheme.
  const colon = value.indexOf(":");
  if (colon >= 0) {
    const head = value.slice(0, colon);
    if (!head.includes("/") && !/^\d/.test(value.slice(colon + 1))) return "home.err.urlScheme";
  }
  return null;
}

/** The link as it will open: http:// in front when no scheme was typed. */
export function linkOf(url: string): string {
  const value = url.trim();
  if (!value) return "";
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(value) ? value : `http://${value}`;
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

export function validatePortal(portal: HomePortal): PortalProblems {
  const out: PortalProblems = { portal: {}, sections: {}, entries: {}, count: 0 };
  const name = portal.name.trim();
  if (!name) out.portal.name = "home.err.nameEmpty";
  else if (Array.from(name).length > HOME_LIMITS.title) out.portal.name = "home.err.titleLong";
  if (portal.sections.length > HOME_LIMITS.sections) out.portal.sections = "home.err.tooManySections";
  if (entryCount(portal) > HOME_LIMITS.entries) out.portal.entries = "home.err.tooManyEntries";
  const label = hostLabel(portal.host);
  if (!/^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(label)) out.portal.host = "home.err.hostLabel";
  out.count += Object.keys(out.portal).length;

  for (const section of portal.sections) {
    if (Array.from(section.title).length > HOME_LIMITS.title) {
      out.sections[section.id] = "home.err.titleLong";
      out.count += 1;
    }
    for (const entry of section.entries) {
      const issues: Partial<Record<EntryField, MessageKey>> = {};
      // An empty name is filled from the link on save.
      if (Array.from(entry.title.trim()).length > HOME_LIMITS.title) {
        issues.title = "home.err.titleLong";
      }
      const url = urlProblem(entry.url);
      if (url) issues.url = url;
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
