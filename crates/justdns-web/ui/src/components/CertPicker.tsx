import { useCallback, useEffect, useState } from "react";

import { InfoHint } from "./InfoHint";
import { api, apiErrorText, type CertLink, type CertOptions } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./CertPicker.module.css";

const SOON_DAYS = 30;
const DAY_MS = 24 * 60 * 60 * 1000;

/** Picker value: "" none, "c:<id>" stored, "o:<id>" JustACME order, "new". */
export type CertChoice = string;

const LOCAL_SUFFIXES = new Set([
  "lan",
  "local",
  "home",
  "internal",
  "intranet",
  "corp",
  "private",
  "localdomain",
  "localhost",
  "test",
  "invalid",
  "example",
  "arpa",
  "justdns",
]);

/** Whether a public CA can issue for `name` (mirror of the server check). */
export function publicName(name: string): boolean {
  const clean = name.trim().replace(/\.$/, "").toLowerCase();
  const labels = clean.replace(/^\*\./, "").split(".");
  if (labels.length < 2 || labels.some((l) => !/^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(l))) return false;
  const tld = labels[labels.length - 1];
  const fritz = clean === "fritz.box" || clean.endsWith(".fritz.box");
  return !/^\d+$/.test(tld) && !LOCAL_SUFFIXES.has(tld) && !fritz;
}

/** Whether certificate name `pattern` covers `name` (one-label wildcards). */
export function covers(pattern: string, name: string): boolean {
  const p = pattern.replace(/\.$/, "").toLowerCase();
  const n = name.replace(/\.$/, "").toLowerCase();
  if (p === n) return true;
  if (!p.startsWith("*.")) return false;
  const dot = n.indexOf(".");
  return dot > 0 && !n.startsWith("*.") && n.slice(dot + 1) === p.slice(2);
}

function coversAll(sans: string[], names: string[]): boolean {
  return names.length > 0 && names.every((name) => sans.some((san) => covers(san, name)));
}

export function linkToChoice(link: CertLink | undefined): CertChoice {
  if (link?.acmeOrderId) return `o:${link.acmeOrderId}`;
  if (link?.certId) return `c:${link.certId}`;
  return "";
}

/** Load the picker data. `null` until loaded or when unavailable. */
export function useCertOptions(): { options: CertOptions | null; reload: () => void } {
  const [options, setOptions] = useState<CertOptions | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    api
      .certOptions(controller.signal)
      .then(setOptions)
      .catch(() => {
        // Picker stays hidden on an older server or an error.
      });
    return () => controller.abort();
  }, [tick]);
  const reload = useCallback(() => setTick((n) => n + 1), []);
  return { options, reload };
}

/** Turn a choice into the link to save. "new" requests (or reuses) an order. */
export async function resolveCertChoice(
  choice: CertChoice,
  names: string[],
  providerId: string,
): Promise<{ link: CertLink; createdOrder: string | null }> {
  if (choice === "new") {
    const result = await api.requestAcmeCert(names, providerId || undefined);
    return { link: { acmeOrderId: result.orderId }, createdOrder: result.reused ? null : result.orderId };
  }
  if (choice.startsWith("o:")) return { link: { acmeOrderId: choice.slice(2) }, createdOrder: null };
  if (choice.startsWith("c:")) return { link: { certId: choice.slice(2) }, createdOrder: null };
  return { link: {}, createdOrder: null };
}

/** Undo an order created for a save that then failed. */
export async function dropCreatedOrder(id: string | null): Promise<void> {
  if (id) await api.deleteAcmeOrder(id).catch(() => undefined);
}

/** Readable text of a failed request. */
export function requestError(err: unknown): string {
  return apiErrorText(err) ?? (err instanceof Error ? err.message : String(err));
}

export function CertPicker({
  options,
  names,
  value,
  onChange,
  providerId,
  onProvider,
  busy,
  showUnavailable = false,
  requestAlways = false,
  infoText,
}: {
  options: CertOptions | null;
  /** Full names the certificate should cover. */
  names: string[];
  value: CertChoice;
  onChange: (choice: CertChoice) => void;
  providerId: string;
  onProvider: (id: string) => void;
  busy: boolean;
  showUnavailable?: boolean;
  /** Offer "new" before the name is known (it is typed after choosing). */
  requestAlways?: boolean;
  /** Replaces the default info text. */
  infoText?: string;
}) {
  const { t, locale } = useI18n();
  const local = names.find((name) => !publicName(name));
  const mayRequest = !!options?.canRequest && (requestAlways || (names.length > 0 && !local));
  // "new" no longer possible (name now local): fall back to none.
  const blocked = !!options && (!options.canRequest || (!requestAlways && !!local));
  useEffect(() => {
    if (value === "new" && blocked) onChange("");
  }, [value, blocked, onChange]);
  if (!options) return null;
  const date = (ms: number) => new Date(ms).toLocaleDateString(locale);

  type Item = { value: string; label: string; match: boolean };
  const items: Item[] = [
    ...options.orders.map((order) => ({
      value: `o:${order.id}`,
      label: order.cert
        ? t(order.cert.expired ? "certLink.optionExpired" : "certLink.optionUntil", {
            name: order.name,
            date: date(order.cert.notAfterMs),
          })
        : t("certLink.optionPending", { name: order.name }),
      match: coversAll(order.domains, names),
    })),
    ...options.certs.map((cert) => ({
      value: `c:${cert.id}`,
      label: t(cert.expired ? "certLink.optionExpired" : "certLink.optionUntil", {
        name: cert.name,
        date: date(cert.notAfterMs),
      }),
      match: coversAll(cert.sans, names),
    })),
    // Stored link to a certificate an order manages.
    ...options.orders
      .filter((order) => order.cert && value === `c:${order.cert.id}`)
      .map((order) => ({
        value,
        label: t("certLink.optionUntil", { name: order.name, date: date(order.cert!.notAfterMs) }),
        match: coversAll(order.domains, names),
      })),
  ];
  const matching = items.filter((item) => item.match);
  const other = items.filter((item) => !item.match);
  const selected = items.find((item) => item.value === value);
  // A stored link to something gone still shows as chosen.
  const dangling = value !== "" && value !== "new" && !selected;

  let note: string | null = null;
  let warn = false;
  if (value === "new" && local) {
    note = t("certLink.requestLocal", { name: local });
    warn = true;
  } else if (value === "new") {
    note = t("certLink.requestHint");
  } else if (selected && !selected.match && names.length > 0) {
    note = t("certLink.noMatch", { name: names.join(", ") });
    warn = true;
  } else if (value === "" && options.canRequest && local) {
    note = t("certLink.requestLocal", { name: local });
  } else if (value === "" && !options.canRequest && showUnavailable) {
    note = t("certLink.requestUnavailable");
  }

  return (
    <div className={styles.picker}>
      <div className={styles.field}>
        <span className={styles.label}>
          {t("certLink.label")}
          <InfoHint label={t("certLink.label")} text={infoText ?? t("certLink.infoHint")} />
        </span>
        <select
          className={styles.select}
          aria-label={t("certLink.label")}
          value={value}
          disabled={busy}
          onChange={(event) => onChange(event.target.value)}
        >
          <option value="">{t("certLink.none")}</option>
          {dangling ? <option value={value}>{t("certLink.badgeMissing")}</option> : null}
          {matching.length > 0 ? (
            <optgroup label={t("certLink.groupMatch")}>
              {matching.map((item) => (
                <option key={item.value} value={item.value}>
                  {item.label}
                </option>
              ))}
            </optgroup>
          ) : null}
          {other.length > 0 ? (
            <optgroup label={t("certLink.groupOther")}>
              {other.map((item) => (
                <option key={item.value} value={item.value}>
                  {item.label}
                </option>
              ))}
            </optgroup>
          ) : null}
          {mayRequest || value === "new" ? (
            <optgroup label={t("certLink.groupNew")}>
              <option value="new">{t("certLink.request")}</option>
            </optgroup>
          ) : null}
        </select>
      </div>
      {value === "new" && options.providers.length > 1 ? (
        <label className={styles.field}>
          <span className={styles.label}>{t("certLink.provider")}</span>
          <select
            className={styles.select}
            value={providerId}
            disabled={busy}
            onChange={(event) => onProvider(event.target.value)}
          >
            {options.providers.map((provider) => (
              <option key={provider.id} value={provider.id}>
                {provider.name}
              </option>
            ))}
          </select>
        </label>
      ) : null}
      {note ? (
        <p className={styles.note} data-warn={warn || undefined} role="status">
          {note}
        </p>
      ) : null}
    </div>
  );
}

type BadgeState = "valid" | "soon" | "expired" | "pending" | "failed" | "missing";

/** Lock chip with the state of a linked certificate. Nothing when unlinked. */
export function CertBadge({
  link,
  options,
  names,
}: {
  link: CertLink;
  options: CertOptions | null;
  names: string[];
}) {
  const { t, locale } = useI18n();
  if (!options || (!link.certId && !link.acmeOrderId)) return null;
  const date = (ms: number) => new Date(ms).toLocaleDateString(locale);

  let state: BadgeState = "missing";
  let notAfter = 0;
  let sans: string[] = [];
  let error = "";
  if (link.acmeOrderId) {
    const order = options.orders.find((o) => o.id === link.acmeOrderId);
    if (order) {
      sans = order.domains;
      if (order.cert) {
        notAfter = order.cert.notAfterMs;
        state = order.cert.expired ? "expired" : "valid";
      } else if (order.lastError && !order.step) {
        state = "failed";
        error = order.lastError;
      } else {
        state = "pending";
      }
    }
  } else if (link.certId) {
    const cert =
      options.certs.find((c) => c.id === link.certId) ??
      options.orders.map((o) => o.cert).find((c) => c?.id === link.certId);
    if (cert) {
      notAfter = cert.notAfterMs;
      sans = cert.sans;
      state = cert.expired ? "expired" : "valid";
    }
  }
  if (state === "valid" && notAfter - Date.now() < SOON_DAYS * DAY_MS) state = "soon";

  const label =
    state === "valid"
      ? t("certLink.badgeValid", { date: date(notAfter) })
      : state === "soon"
        ? t("certLink.badgeSoon", { date: date(notAfter) })
        : state === "expired"
          ? t("certLink.badgeExpired")
          : state === "pending"
            ? t("certLink.badgePending")
            : state === "failed"
              ? t("certLink.badgeFailed", { error })
              : t("certLink.badgeMissing");
  const mismatch = sans.length > 0 && !coversAll(sans, names);
  const title = mismatch ? t("certLink.badgeNoMatch", { label }) : label;

  return (
    <span
      className={styles.badge}
      data-state={mismatch && (state === "valid" || state === "soon") ? "soon" : state}
      title={title}
      aria-label={title}
      role="img"
    >
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <rect x="5" y="10.5" width="14" height="10" rx="2.5" />
        <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
      </svg>
      {notAfter > 0 && state !== "pending" && state !== "failed" ? (
        <span className={styles.badgeText}>{date(notAfter)}</span>
      ) : null}
    </span>
  );
}
