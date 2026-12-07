// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { NavLink } from "react-router-dom";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Modal } from "../components/Modal";
import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import {
  api,
  ApiError,
  apiErrorText,
  type AcmeAccount,
  type AcmeCa,
  type AcmeOrder,
  type AcmeProvider,
  type AcmeProviderKind,
  type AcmeProviderSettings,
  type AcmeStep,
  type AcmeTsigAlg,
  type AcmeView,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import rw from "./Rewrites.module.css";
import s from "./JustAcme.module.css";

const DAY = 24 * 60 * 60 * 1000;
const POLL_MS = 2000;

const CA_LABEL: Record<AcmeCa, string> = {
  letsEncrypt: "Let's Encrypt",
  letsEncryptStaging: "Let's Encrypt Staging",
  zeroSsl: "ZeroSSL",
};

/** Setup steps shown in the dialogs, one list per provider or CA. */
type GuideTopic = AcmeProviderKind | "zeroSsl";
const GUIDE_STEPS: Record<GuideTopic, MessageKey[]> = {
  cloudflare: ["acme.guideCf1", "acme.guideCf2", "acme.guideCf3", "acme.guideCf4", "acme.guideCf5"],
  desec: ["acme.guideDesec1", "acme.guideDesec2", "acme.guideDesec3", "acme.guideDesec4"],
  hetzner: ["acme.guideHetzner1", "acme.guideHetzner2", "acme.guideHetzner3", "acme.guideHetzner4", "acme.guideHetzner5"],
  rfc2136: ["acme.guideRfc1", "acme.guideRfc2", "acme.guideRfc3", "acme.guideRfc4"],
  zeroSsl: ["acme.guideZero1", "acme.guideZero2", "acme.guideZero3", "acme.guideZero4"],
};
const BIND_SNIPPET = `key "acme-update" {
    algorithm hmac-sha256;
    secret "…";
};

zone "example.com" {
    type primary;
    file "/var/lib/bind/example.com.zone";
    update-policy { grant acme-update zonesub TXT; };
};`;

function SetupGuide({ topic, wide }: { topic: GuideTopic; wide?: boolean }) {
  const { t } = useI18n();
  const name = topic === "zeroSsl" ? "ZeroSSL" : KIND_LABEL[topic];
  return (
    <details className={s.guide} data-wide={wide || undefined}>
      <summary>{t("acme.guideTitle", { name })}</summary>
      <ol className={s.guideSteps}>
        {GUIDE_STEPS[topic].map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ol>
      {topic === "rfc2136" ? <pre className={s.guideCode}>{BIND_SNIPPET}</pre> : null}
      {topic !== "zeroSsl" ? <p className={rw.hint}>{t("acme.guideAfter")}</p> : null}
    </details>
  );
}

const KIND_LABEL: Record<AcmeProviderKind, string> = {
  cloudflare: "Cloudflare",
  desec: "deSEC",
  hetzner: "Hetzner",
  rfc2136: "RFC 2136",
};

const STEPS: AcmeStep[] = ["account", "order", "dns", "propagation", "validate", "finalize", "download"];

const STEP_LABEL: Record<AcmeStep, MessageKey> = {
  queued: "acme.step.queued",
  account: "acme.step.account",
  order: "acme.step.order",
  dns: "acme.step.dns",
  propagation: "acme.step.propagation",
  validate: "acme.step.validate",
  finalize: "acme.step.finalize",
  download: "acme.step.download",
};

const EMPTY_SETTINGS: AcmeProviderSettings = {
  server: "",
  zone: "",
  keyName: "",
  algorithm: "hmac-sha256",
};

const ICON = {
  edit: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 20h4L19 9l-4-4L4 16v4z" />
      <path d="m13.5 6.5 4 4" />
    </svg>
  ),
  trash: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 7h16M10 11v6M14 11v6" />
      <path d="M6 7l1 13h10l1-13M9 7V4h6v3" />
    </svg>
  ),
  renew: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M20 11a8 8 0 0 0-14.5-4.6L4 8" />
      <path d="M4 4v4h4" />
      <path d="M4 13a8 8 0 0 0 14.5 4.6L20 16" />
      <path d="M20 20v-4h-4" />
    </svg>
  ),
  dns: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c3 3 3 14 0 17M12 3.5c-3 3-3 14 0 17" />
    </svg>
  ),
  warn: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 4 3 20h18L12 4z" />
      <path d="M12 10v5M12 17.5v.01" />
    </svg>
  ),
};

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) => (i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part));
}

function splitNames(raw: string): string[] {
  return raw
    .split(/[\s,;]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}

type State = "ok" | "run" | "err" | "wait";

function stateOf(order: AcmeOrder): State {
  if (order.step) return "run";
  if (order.cert?.expired) return "err";
  if (order.lastError && order.failures > 0) return "err";
  return order.cert ? "ok" : "wait";
}

export function JustAcme() {
  const { t, lang } = useI18n();
  const { isAdmin } = useAuth();
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.justAcme?.enabled ?? false;

  const [view, setView] = useState<AcmeView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [orderEdit, setOrderEdit] = useState<AcmeOrder | "new" | null>(null);
  const [providerEdit, setProviderEdit] = useState<AcmeProvider | "new" | null>(null);
  const [testing, setTesting] = useState<AcmeProvider | null>(null);
  const [confirm, setConfirm] = useState<{
    kind: "order" | "provider";
    id: string;
    name: string;
    /** Revocation failed: next confirm deletes without it. */
    revokeError?: string;
  } | null>(null);

  // Answers older than the last write are dropped.
  const seq = useRef(0);
  const load = useCallback(
    (signal?: AbortSignal) => {
      const mine = ++seq.current;
      return api
        .acme(signal)
        .then((next) => {
          if (mine !== seq.current) return null;
          setView(next);
          setError((e) => (e === t("acme.loadFailed") ? null : e));
          return next;
        })
        .catch(() => {
          if (!signal?.aborted && mine === seq.current) setError(t("acme.loadFailed"));
          return null;
        });
    },
    [t],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  // Poll while an order runs.
  const running = view?.orders.some((o) => o.step !== null) ?? false;
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => void load(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [running, load]);

  const canWrite = isAdmin && moduleOn && (view?.isPrimary ?? false);
  const orders = view?.orders ?? [];
  const providers = view?.providers ?? [];
  const runningCount = orders.filter((o) => stateOf(o) === "run").length;
  const attention = orders.filter((o) => stateOf(o) === "err").length;

  /** Run a write; the server answers with the new view. */
  async function run(action: () => Promise<AcmeView | unknown>): Promise<boolean> {
    setBusy(true);
    setError(null);
    seq.current++;
    try {
      const next = await action();
      seq.current++;
      if (next && typeof next === "object" && "orders" in next) setView(next as AcmeView);
      else await load();
      return true;
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
      return false;
    } finally {
      setBusy(false);
    }
  }

  function setAutoRenew(order: AcmeOrder, autoRenew: boolean) {
    void run(() =>
      api.updateAcmeOrder(order.id, {
        name: order.name,
        domains: order.domains,
        ca: order.ca,
        providerId: order.providerId,
        autoRenew,
      }),
    );
  }

  async function confirmDelete() {
    if (!confirm) return;
    if (confirm.kind === "order") {
      setBusy(true);
      setError(null);
      seq.current++;
      try {
        const next = await api.deleteAcmeOrder(confirm.id, confirm.revokeError !== undefined);
        seq.current++;
        setView(next);
        setConfirm(null);
      } catch (err) {
        const text = apiErrorText(err) ?? t("common.saveFailed");
        if (err instanceof ApiError && err.status === 502) setConfirm({ ...confirm, revokeError: text.replace(/^revocation failed: /, "") });
        else setError(text);
      } finally {
        setBusy(false);
      }
      return;
    }
    const ok = await run(() => api.deleteAcmeProvider(confirm.id));
    if (ok) setConfirm(null);
  }

  const date = (ms: number) =>
    new Date(ms).toLocaleDateString(lang, { year: "numeric", month: "short", day: "numeric" });
  const providerName = (id: string) => providers.find((p) => p.id === id)?.name ?? t("acme.providerGone");

  function validity(order: AcmeOrder): { main: string; sub: string } {
    if (!order.cert) {
      return { main: t("acme.noCertYet"), sub: order.step ? t("acme.fetching") : "" };
    }
    const left = Math.floor((order.cert.notAfterMs - Date.now()) / DAY);
    if (order.cert.expired) return { main: date(order.cert.notAfterMs), sub: t("acme.expired") };
    if (!order.autoRenew) return { main: date(order.cert.notAfterMs), sub: t("acme.daysLeft", { n: left }) };
    const renewAt = order.cert.notAfterMs - (view?.renewDays ?? 30) * DAY;
    return {
      main: date(order.cert.notAfterMs),
      sub: renewAt <= Date.now() ? t("acme.daysLeft", { n: left }) : t("acme.renewFrom", { date: date(renewAt) }),
    };
  }

  function errorLine(order: AcmeOrder): string | null {
    if (!order.lastError || order.failures === 0) return null;
    const next =
      order.nextTryMs > Date.now() && order.autoRenew
        ? ` · ${t("acme.nextTry", {
            time: new Date(order.nextTryMs).toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit" }),
          })}`
        : "";
    return `${order.lastError}${next}`;
  }

  return (
    <div className={rw.page}>
      <header className={rw.head}>
        <div className={rw.headText}>
          <h1 className={rw.title}>
            {t("acme.title")}
            <InfoHint label={t("acme.title")} text={t("acme.hint", { days: view?.renewDays ?? 30 })} />
          </h1>
          <p className={rw.say}>
            {orders.length > 0
              ? rich(t(orders.length === 1 ? "acme.sentenceOne" : "acme.sentence", { n: "§0§", run: "§1§", err: "§2§" }), [
                  orders.length,
                  runningCount,
                  attention,
                ])
              : t("acme.lead")}
          </p>
        </div>
      </header>

      {loaded && !moduleOn ? (
        <div className={s.notice} role="status">
          <p>{t("acme.moduleOff")}</p>
          <NavLink to="/module" className={s.noticeLink}>
            {t("acme.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}
      {view && moduleOn && !view.isPrimary ? (
        <div className={s.notice} role="status">
          <p>{t(view.needsPrimary ? "acme.needsPrimary" : "acme.follower")}</p>
        </div>
      ) : null}
      {view && !view.certsAvailable ? (
        <p className={rw.banner} role="alert">
          {t("acme.noStore")}
        </p>
      ) : null}
      {error ? (
        <p className={rw.banner} role="alert">
          {error}
        </p>
      ) : null}

      <section className={rw.card}>
        <div className={`${rw.composer} ${s.toolbar}`} data-quiet>
          <p className={rw.hint}>{t("acme.toolbarHint")}</p>
          {canWrite ? (
            <span className={s.toolbarActions}>
              <button type="button" className={rw.btnGhost} onClick={() => setProviderEdit("new")}>
                {t("acme.providerCreate")}
              </button>
              <button
                type="button"
                className={rw.btn}
                disabled={providers.length === 0}
                title={providers.length === 0 ? t("acme.needProvider") : undefined}
                onClick={() => setOrderEdit("new")}
              >
                {t("acme.orderCreate")}
              </button>
            </span>
          ) : null}
        </div>
        {orders.length === 0 ? (
          <div className={rw.empty}>
            <h3>{t("acme.emptyTitle")}</h3>
            <p>{providers.length === 0 ? t("acme.emptyNoProvider") : t("acme.empty")}</p>
          </div>
        ) : (
          <>
            <div className={`${rw.thead} ${s.grid}`}>
              <span>{t("acme.colStatus")}</span>
              <span>{t("acme.colName")}</span>
              <span>{t("acme.colCa")}</span>
              <span>{t("acme.colValid")}</span>
              <span>{t("acme.colAuto")}</span>
              <span />
            </div>
            <ul className={rw.rows}>
              {orders.map((order) => {
                const state = stateOf(order);
                const valid = validity(order);
                const err = errorLine(order);
                return (
                  <li key={order.id} className={`${rw.row} ${s.grid}`}>
                    <StatePill order={order} state={state} />
                    <span className={s.stack}>
                      <span className={s.orderName}>{order.name}</span>
                      <span className={rw.targets}>
                        {order.domains.map((d) => (
                          <span key={d} className={rw.ip}>
                            {d}
                          </span>
                        ))}
                      </span>
                      {state === "run" && order.step !== "queued" ? <Steps at={order.step} /> : null}
                      {err ? (
                        <span className={s.errLine} title={err}>
                          {ICON.warn}
                          <span className={s.errText}>{err}</span>
                        </span>
                      ) : null}
                    </span>
                    <span className={s.stack}>
                      <span>{CA_LABEL[order.ca]}</span>
                      <span className={rw.usage}>{providerName(order.providerId)}</span>
                    </span>
                    <span className={s.stack}>
                      <span className={s.mono}>{valid.main}</span>
                      {valid.sub ? <span className={rw.usage}>{valid.sub}</span> : null}
                    </span>
                    <span className={s.auto}>
                      <Toggle
                        checked={order.autoRenew}
                        disabled={!canWrite || busy}
                        label={t("acme.autoAria", { name: order.name })}
                        onChange={(v) => setAutoRenew(order, v)}
                      />
                      <span className={rw.usage}>{order.autoRenew ? t("acme.autoOn") : t("acme.autoOff")}</span>
                    </span>
                    <span className={rw.rowActions}>
                      {canWrite ? (
                        <>
                          <button
                            type="button"
                            className={rw.btnGhost}
                            data-size="sm"
                            disabled={busy || state === "run"}
                            onClick={() => void run(() => api.issueAcmeOrder(order.id))}
                          >
                            {ICON.renew}
                            {state === "run" ? t("acme.running") : t("acme.renewNow")}
                          </button>
                          <button
                            type="button"
                            className={rw.iconBtn}
                            title={t("acme.edit")}
                            aria-label={t("acme.edit")}
                            disabled={busy || state === "run"}
                            onClick={() => setOrderEdit(order)}
                          >
                            {ICON.edit}
                          </button>
                          <button
                            type="button"
                            className={rw.iconBtn}
                            data-danger="true"
                            title={t("acme.remove")}
                            aria-label={t("acme.remove")}
                            disabled={busy || state === "run"}
                            onClick={() => setConfirm({ kind: "order", id: order.id, name: order.name })}
                          >
                            {ICON.trash}
                          </button>
                        </>
                      ) : null}
                    </span>
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </section>

      <section className={rw.section}>
        <div className={rw.sectionHead}>
          <h2 className={rw.sectionTitle}>{t("acme.providersTitle")}</h2>
          <p className={rw.sectionLead}>{t("acme.providersLead")}</p>
        </div>
        <section className={rw.card}>
          {providers.length === 0 ? (
            <div className={rw.empty}>
              <p>{t("acme.providersEmpty")}</p>
            </div>
          ) : (
            <ul className={rw.rows}>
              {providers.map((p) => (
                <li key={p.id} className={`${rw.row} ${s.gridP}`}>
                  <span className={s.provGlyph} aria-hidden="true">
                    {ICON.dns}
                  </span>
                  <span className={s.stack}>
                    <span className={s.orderName}>{p.name}</span>
                    <span className={rw.usage}>
                      {KIND_LABEL[p.kind]}
                      {p.kind === "rfc2136"
                        ? ` · ${p.settings.server} · ${p.settings.zone} · ${p.settings.algorithm}`
                        : ` · ${t("acme.apiToken")}`}
                    </span>
                  </span>
                  <span className={rw.usage}>
                    {p.usedBy === 0
                      ? t("acme.unused")
                      : p.usedBy === 1
                        ? t("acme.usedOne")
                        : t("acme.usedMany", { n: p.usedBy })}
                  </span>
                  <span className={rw.rowActions}>
                    {canWrite ? (
                      <>
                        <button
                          type="button"
                          className={rw.btnGhost}
                          data-size="sm"
                          disabled={busy}
                          onClick={() => setTesting(p)}
                        >
                          {t("acme.test")}
                        </button>
                        <button
                          type="button"
                          className={rw.iconBtn}
                          title={t("acme.edit")}
                          aria-label={t("acme.edit")}
                          disabled={busy}
                          onClick={() => setProviderEdit(p)}
                        >
                          {ICON.edit}
                        </button>
                        <button
                          type="button"
                          className={rw.iconBtn}
                          data-danger="true"
                          title={p.usedBy > 0 ? t("acme.providerInUse") : t("acme.remove")}
                          aria-label={t("acme.remove")}
                          disabled={busy || p.usedBy > 0}
                          onClick={() => setConfirm({ kind: "provider", id: p.id, name: p.name })}
                        >
                          {ICON.trash}
                        </button>
                      </>
                    ) : null}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </section>
      </section>

      {view ? (
        <section className={rw.section}>
          <div className={rw.sectionHead}>
            <h2 className={rw.sectionTitle}>{t("acme.accountTitle")}</h2>
            <p className={rw.sectionLead}>{t("acme.accountLead")}</p>
          </div>
          <section className={rw.card}>
            <AccountPanel view={view} canWrite={canWrite} busy={busy} onRun={run} />
          </section>
        </section>
      ) : null}

      {orderEdit && view ? (
        <OrderDialog
          view={view}
          order={orderEdit === "new" ? null : orderEdit}
          onClose={() => setOrderEdit(null)}
          onSaved={(next) => {
            setView(next);
            setOrderEdit(null);
          }}
        />
      ) : null}
      {providerEdit ? (
        <ProviderDialog
          provider={providerEdit === "new" ? null : providerEdit}
          onClose={() => setProviderEdit(null)}
          onSaved={(next) => {
            setView(next);
            setProviderEdit(null);
          }}
        />
      ) : null}
      {testing ? <TestDialog provider={testing} orders={orders} onClose={() => setTesting(null)} /> : null}
      {confirm ? (
        <ConfirmDialog
          title={confirm.kind === "order" ? t("acme.confirmOrderTitle") : t("acme.confirmProviderTitle")}
          body={
            confirm.kind === "order"
              ? t("acme.confirmOrderBody", { name: confirm.name })
              : t("acme.confirmProviderBody", { name: confirm.name })
          }
          details={
            confirm.revokeError ? (
              <p role="alert">{t("acme.revokeFailed", { error: confirm.revokeError })}</p>
            ) : undefined
          }
          confirmLabel={confirm.revokeError ? t("acme.removeUnrevoked") : t("acme.remove")}
          cancelLabel={t("acme.cancel")}
          busy={busy}
          onConfirm={() => void confirmDelete()}
          onCancel={() => setConfirm(null)}
        />
      ) : null}
    </div>
  );
}

function StatePill({ order, state }: { order: AcmeOrder; state: State }) {
  const { t } = useI18n();
  if (state === "run" && order.step) {
    return (
      <span className={s.pill} data-state="run">
        <span className={s.spin} aria-hidden="true" />
        {t(STEP_LABEL[order.step])}
      </span>
    );
  }
  const label: Record<Exclude<State, "run">, MessageKey> = {
    ok: "acme.stateOk",
    err: order.cert?.expired ? "acme.stateExpired" : "acme.stateFailed",
    wait: "acme.stateWait",
  };
  return (
    <span className={s.pill} data-state={state}>
      {t(label[state as Exclude<State, "run">])}
    </span>
  );
}

function Steps({ at }: { at: AcmeStep | null }) {
  const { t } = useI18n();
  const index = at ? STEPS.indexOf(at) : -1;
  return (
    <ol className={s.steps}>
      {STEPS.map((step, i) => (
        <li
          key={step}
          data-done={i < index || undefined}
          data-now={i === index || undefined}
          aria-current={i === index ? "step" : undefined}
        >
          <span className={s.stepDot} aria-hidden="true" />
          {t(STEP_LABEL[step])}
        </li>
      ))}
    </ol>
  );
}

type AccountState = "ready" | "unchecked" | "error" | "missing";

function accountState(a: AcmeAccount): AccountState {
  if (!a.credentialsSet) return "missing";
  if (a.lastError) return "error";
  // Konto im Einsatz (Zertifikate) gilt auch ohne Pruefung als bereit.
  if (a.registeredMs > 0 || (a.keySet && a.certs > 0)) return "ready";
  return "unchecked";
}

const ACCOUNT_PILL: Record<AccountState, { state: State; label: MessageKey }> = {
  ready: { state: "ok", label: "acme.accReady" },
  unchecked: { state: "wait", label: "acme.accUnchecked" },
  error: { state: "err", label: "acme.accError" },
  missing: { state: "wait", label: "acme.accMissing" },
};

function maskKid(kid: string): string {
  return kid.length > 10 ? `${kid.slice(0, 4)}…${kid.slice(-4)}` : kid;
}

function Check({ done, children }: { done: boolean; children: ReactNode }) {
  return (
    <li className={s.check} data-done={done || undefined}>
      <span className={s.checkMark} aria-hidden="true">
        {done ? "✓" : ""}
      </span>
      <span>{children}</span>
    </li>
  );
}

/** Kontokarte: Status je CA, Pruefen, ZeroSSL-Zugangsdaten, E-Mail. */
function AccountPanel({
  view,
  canWrite,
  busy,
  onRun,
}: {
  view: AcmeView;
  canWrite: boolean;
  busy: boolean;
  onRun: (action: () => Promise<unknown>) => Promise<boolean>;
}) {
  const { t, lang } = useI18n();
  const [email, setEmail] = useState(view.email);
  const [kid, setKid] = useState(view.zerosslKid);
  const [hmac, setHmac] = useState("");
  const [editEab, setEditEab] = useState(false);
  const [checking, setChecking] = useState<AcmeCa | null>(null);

  useEffect(() => {
    setEmail(view.email);
    setKid(view.zerosslKid);
  }, [view.email, view.zerosslKid]);

  const when = (ms: number) =>
    new Date(ms).toLocaleString(lang, { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
  const accounts = view.accounts ?? [];
  const ready = accounts.filter((a) => accountState(a) === "ready").length;
  const locked = !canWrite || busy || checking !== null;

  async function check(ca: AcmeCa) {
    setChecking(ca);
    try {
      await onRun(() => api.checkAcmeAccount(ca));
    } finally {
      setChecking(null);
    }
  }

  async function saveEab(event: FormEvent) {
    event.preventDefault();
    const ok = await onRun(() =>
      api.saveAcmeSettings({ email: view.email, zerosslKid: kid, zerosslHmac: hmac.trim() ? hmac : undefined }),
    );
    if (!ok) return;
    setHmac("");
    setEditEab(false);
    // Gleich pruefen: sofort sichtbar, ob die Daten passen.
    if (kid.trim() && view.isPrimary && !view.needsPrimary) await check("zeroSsl");
  }

  async function saveEmail(event: FormEvent) {
    event.preventDefault();
    await onRun(() => api.saveAcmeSettings({ email, zerosslKid: view.zerosslKid }));
  }

  return (
    <div className={s.accPanel}>
      <div className={s.accHead}>
        <div className={s.stack}>
          <span className={s.orderName}>{t("acme.accReadyCount", { ready, total: accounts.length })}</span>
          <span className={s.accMeta}>{ready > 0 ? t("acme.accReadyLead") : t("acme.accNoneReady")}</span>
        </div>
        <span className={s.accPills}>
          {accounts.map((a) => (
            <span key={a.ca} className={s.pill} data-state={ACCOUNT_PILL[accountState(a)].state}>
              {CA_LABEL[a.ca]}
            </span>
          ))}
        </span>
      </div>

      {!view.isPrimary ? <p className={rw.hint}>{t("acme.accPrimaryOnly")}</p> : null}

      <div className={s.accTiles}>
        {accounts.map((a) => {
          const st = accountState(a);
          const zero = a.ca === "zeroSsl";
          const registered = a.registeredMs > 0 || (a.keySet && a.certs > 0);
          return (
            <section key={a.ca} className={s.accTile} aria-label={CA_LABEL[a.ca]}>
              <div className={s.accTileHead}>
                <span className={s.orderName}>{CA_LABEL[a.ca]}</span>
                {checking === a.ca ? (
                  <span className={s.pill} data-state="run">
                    <span className={s.spin} aria-hidden="true" />
                    {t("acme.accChecking")}
                  </span>
                ) : (
                  <span className={s.pill} data-state={ACCOUNT_PILL[st].state}>
                    {t(ACCOUNT_PILL[st].label)}
                  </span>
                )}
              </div>
              <ul className={s.checks}>
                {zero ? (
                  <Check done={a.credentialsSet}>
                    {a.credentialsSet
                      ? t("acme.accEab", { kid: maskKid(view.zerosslKid) })
                      : t("acme.accEabMissing")}
                  </Check>
                ) : null}
                <Check done={a.keySet}>{a.keySet ? t("acme.accKey") : t("acme.accKeyMissing")}</Check>
                <Check done={registered && !a.lastError}>
                  {a.registeredMs > 0
                    ? t("acme.accRegistered", { date: when(a.registeredMs) })
                    : registered
                      ? t("acme.accRegisteredInUse")
                      : t("acme.accNotRegistered")}
                </Check>
                <Check done={a.certs > 0}>
                  {a.certs === 1
                    ? t("acme.accCertsOne")
                    : a.certs > 1
                      ? t("acme.accCerts", { count: a.certs })
                      : t("acme.accCertsNone")}
                </Check>
              </ul>
              {a.lastError ? (
                <p className={s.errLine} role="status">
                  <span className={s.errText}>{t("acme.accCaSaid", { error: a.lastError.replace(/^CA: /, "") })}</span>
                </p>
              ) : null}
              {a.checkedMs > 0 ? <span className={s.accMeta}>{t("acme.accChecked", { date: when(a.checkedMs) })}</span> : null}

              {zero && (editEab || !a.credentialsSet) ? (
                <form className={s.accEab} onSubmit={saveEab}>
                  <label className={s.field}>
                    <span className={s.label}>{t("acme.eabKid")}</span>
                    <input
                      className={`${rw.inp} ${rw.mono}`}
                      value={kid}
                      disabled={locked}
                      spellCheck={false}
                      autoComplete="off"
                      onChange={(e) => setKid(e.target.value)}
                    />
                  </label>
                  <label className={s.field}>
                    <span className={s.label}>{t("acme.eabHmac")}</span>
                    <input
                      className={`${rw.inp} ${rw.mono}`}
                      type="password"
                      value={hmac}
                      disabled={locked}
                      autoComplete="new-password"
                      placeholder={view.zerosslHmacSet ? t("acme.secretKeep") : ""}
                      onChange={(e) => setHmac(e.target.value)}
                    />
                  </label>
                  <SetupGuide topic="zeroSsl" wide />
                  {a.credentialsSet ? <p className={rw.hint}>{t("acme.accEabChangeNote")}</p> : null}
                  <span className={s.accActions}>
                    {a.credentialsSet ? (
                      <button type="button" className={rw.btnGhost} data-size="sm" onClick={() => setEditEab(false)}>
                        {t("acme.cancel")}
                      </button>
                    ) : null}
                    <button type="submit" className={rw.btn} data-size="sm" disabled={locked || !kid.trim()}>
                      {t("acme.accSaveCheck")}
                    </button>
                  </span>
                </form>
              ) : (
                <span className={s.accActions}>
                  {zero ? (
                    <button
                      type="button"
                      className={rw.btnGhost}
                      data-size="sm"
                      disabled={locked}
                      onClick={() => setEditEab(true)}
                    >
                      {t("acme.accEditEab")}
                    </button>
                  ) : null}
                  {a.credentialsSet ? (
                    <button
                      type="button"
                      className={st === "ready" ? rw.btnGhost : rw.btn}
                      data-size="sm"
                      disabled={locked || !view.isPrimary || view.needsPrimary}
                      onClick={() => void check(a.ca)}
                    >
                      {st === "ready" ? t("acme.accRecheck") : t("acme.accCheck")}
                    </button>
                  ) : null}
                </span>
              )}
            </section>
          );
        })}
      </div>

      <form className={s.accEmail} onSubmit={saveEmail}>
        <label className={s.field}>
          <span className={s.label}>{t("acme.email")}</span>
          <input
            className={rw.inp}
            type="email"
            value={email}
            disabled={!canWrite || busy}
            placeholder="admin@example.com"
            onChange={(e) => setEmail(e.target.value)}
          />
        </label>
        <button
          type="submit"
          className={rw.btnGhost}
          data-size="sm"
          disabled={!canWrite || busy || email === view.email}
        >
          {t("acme.save")}
        </button>
      </form>
    </div>
  );
}

function OrderDialog({
  view,
  order,
  onClose,
  onSaved,
}: {
  view: AcmeView;
  order: AcmeOrder | null;
  onClose: () => void;
  onSaved: (view: AcmeView) => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(order?.name ?? "");
  const [domains, setDomains] = useState(order?.domains.join(", ") ?? "");
  const [providerId, setProviderId] = useState(() => {
    const known = view.providers.some((p) => p.id === order?.providerId);
    return known && order ? order.providerId : (view.providers[0]?.id ?? "");
  });
  const [ca, setCa] = useState<AcmeCa>(order?.ca ?? "letsEncrypt");
  const [autoRenew, setAutoRenew] = useState(order?.autoRenew ?? true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const names = splitNames(domains);
  const zeroSslMissing = ca === "zeroSsl" && (!view.zerosslKid || !view.zerosslHmacSet);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const body = { name: name.trim() || names[0] || "", domains: names, ca, providerId, autoRenew };
      onSaved(order ? await api.updateAcmeOrder(order.id, body) : await api.createAcmeOrder(body));
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open onClose={onClose} title={order ? t("acme.orderEditTitle") : t("acme.orderCreate")} variant="wide">
      <form className={s.dialog} onSubmit={submit}>
        <label className={s.field}>
          <span className={s.label}>{t("acme.domains")}</span>
          <input
            className={`${rw.inp} ${rw.mono}`}
            value={domains}
            autoFocus
            spellCheck={false}
            autoComplete="off"
            placeholder="dns.example.com, *.home.example.com"
            onChange={(e) => setDomains(e.target.value)}
          />
          <span className={rw.hint}>{t("acme.domainsHint", { n: view.maxDomains })}</span>
        </label>
        <label className={s.field}>
          <span className={s.label}>{t("acme.name")}</span>
          <input
            className={rw.inp}
            value={name}
            maxLength={64}
            placeholder={names[0] ?? t("acme.namePlaceholder")}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <div className={s.field}>
          <span className={s.label}>{t("acme.provider")}</span>
          <select
            className={rw.inp}
            value={providerId}
            aria-label={t("acme.provider")}
            onChange={(e) => setProviderId(e.target.value)}
          >
            {view.providers.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name} ({KIND_LABEL[p.kind]})
              </option>
            ))}
          </select>
        </div>
        <div className={s.field}>
          <span className={s.label}>{t("acme.ca")}</span>
          <Seg
            ariaLabel={t("acme.ca")}
            value={ca}
            onChange={setCa}
            options={[
              { value: "letsEncrypt", label: "Let's Encrypt" },
              { value: "letsEncryptStaging", label: t("acme.caStaging") },
              { value: "zeroSsl", label: "ZeroSSL" },
            ]}
          />
          <span className={rw.hint}>
            {zeroSslMissing ? t("acme.zeroSslMissing") : ca === "letsEncryptStaging" ? t("acme.stagingHint") : ""}
          </span>
        </div>
        <div className={s.toggleRow}>
          <span className={s.stack}>
            <span className={s.label}>{t("acme.colAuto")}</span>
            <span className={rw.hint}>{t("acme.autoHint", { days: view.renewDays })}</span>
          </span>
          <Toggle checked={autoRenew} onChange={setAutoRenew} label={t("acme.colAuto")} />
        </div>
        {error ? (
          <p className={s.formError} role="alert">
            {error}
          </p>
        ) : null}
        <div className={s.dialogActions}>
          <button type="button" className={rw.btnGhost} onClick={onClose} disabled={busy}>
            {t("acme.cancel")}
          </button>
          <button type="submit" className={rw.btn} disabled={busy || names.length === 0 || !providerId || zeroSslMissing}>
            {order ? t("acme.save") : t("acme.orderSubmit")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function ProviderDialog({
  provider,
  onClose,
  onSaved,
}: {
  provider: AcmeProvider | null;
  onClose: () => void;
  onSaved: (view: AcmeView) => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(provider?.name ?? "");
  const [kind, setKind] = useState<AcmeProviderKind>(provider?.kind ?? "cloudflare");
  const [settings, setSettings] = useState<AcmeProviderSettings>(provider?.settings ?? EMPTY_SETTINGS);
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const rfc = kind === "rfc2136";
  const needSecret = !provider?.secretSet || provider.kind !== kind;
  const ready =
    name.trim() !== "" &&
    (!needSecret || secret.trim() !== "") &&
    (!rfc || (settings.server.trim() !== "" && settings.zone.trim() !== "" && settings.keyName.trim() !== ""));

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const body = {
        name: name.trim(),
        kind,
        settings: rfc ? settings : EMPTY_SETTINGS,
        secret: secret.trim() ? secret.trim() : undefined,
      };
      onSaved(provider ? await api.updateAcmeProvider(provider.id, body) : await api.createAcmeProvider(body));
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
    } finally {
      setBusy(false);
    }
  }

  const set = (patch: Partial<AcmeProviderSettings>) => setSettings((prev) => ({ ...prev, ...patch }));
  const secretHint: Record<AcmeProviderKind, MessageKey> = {
    cloudflare: "acme.secretCloudflare",
    desec: "acme.secretDesec",
    hetzner: "acme.secretHetzner",
    rfc2136: "acme.secretTsig",
  };

  return (
    <Modal
      open
      onClose={onClose}
      title={provider ? t("acme.providerEditTitle") : t("acme.providerCreate")}
      variant="wide"
    >
      <form className={s.dialog} onSubmit={submit}>
        <div className={s.field}>
          <span className={s.label}>{t("acme.kind")}</span>
          <Seg
            ariaLabel={t("acme.kind")}
            value={kind}
            onChange={setKind}
            options={(Object.keys(KIND_LABEL) as AcmeProviderKind[]).map((k) => ({ value: k, label: KIND_LABEL[k] }))}
          />
        </div>
        <SetupGuide key={kind} topic={kind} />
        <label className={s.field}>
          <span className={s.label}>{t("acme.name")}</span>
          <input
            className={rw.inp}
            value={name}
            maxLength={64}
            autoFocus
            placeholder={t("acme.providerNamePlaceholder")}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        {rfc ? (
          <div className={s.pair}>
            <label className={s.field}>
              <span className={s.label}>{t("acme.server")}</span>
              <input
                className={`${rw.inp} ${rw.mono}`}
                value={settings.server}
                spellCheck={false}
                placeholder="10.0.0.53"
                onChange={(e) => set({ server: e.target.value })}
              />
            </label>
            <label className={s.field}>
              <span className={s.label}>{t("acme.zone")}</span>
              <input
                className={`${rw.inp} ${rw.mono}`}
                value={settings.zone}
                spellCheck={false}
                placeholder="example.com"
                onChange={(e) => set({ zone: e.target.value })}
              />
            </label>
            <label className={s.field}>
              <span className={s.label}>{t("acme.keyName")}</span>
              <input
                className={`${rw.inp} ${rw.mono}`}
                value={settings.keyName}
                spellCheck={false}
                placeholder="acme-update"
                onChange={(e) => set({ keyName: e.target.value })}
              />
            </label>
            <label className={s.field}>
              <span className={s.label}>{t("acme.algorithm")}</span>
              <select
                className={rw.inp}
                value={settings.algorithm}
                onChange={(e) => set({ algorithm: e.target.value as AcmeTsigAlg })}
              >
                <option value="hmac-sha256">hmac-sha256</option>
                <option value="hmac-sha384">hmac-sha384</option>
                <option value="hmac-sha512">hmac-sha512</option>
              </select>
            </label>
          </div>
        ) : null}
        <label className={s.field}>
          <span className={s.label}>{rfc ? t("acme.tsigKey") : t("acme.apiToken")}</span>
          <input
            className={`${rw.inp} ${rw.mono}`}
            type="password"
            value={secret}
            autoComplete="new-password"
            placeholder={needSecret ? "" : t("acme.secretKeep")}
            onChange={(e) => setSecret(e.target.value)}
          />
          <span className={rw.hint}>{t(secretHint[kind])}</span>
        </label>
        {error ? (
          <p className={s.formError} role="alert">
            {error}
          </p>
        ) : null}
        <div className={s.dialogActions}>
          <button type="button" className={rw.btnGhost} onClick={onClose} disabled={busy}>
            {t("acme.cancel")}
          </button>
          <button type="submit" className={rw.btn} disabled={busy || !ready}>
            {t("acme.save")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function TestDialog({
  provider,
  orders,
  onClose,
}: {
  provider: AcmeProvider;
  orders: AcmeOrder[];
  onClose: () => void;
}) {
  const { t } = useI18n();
  const first = orders.find((o) => o.providerId === provider.id)?.domains[0] ?? "";
  const [domain, setDomain] = useState(first.replace(/^\*\./, ""));
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setResult(null);
    try {
      const found = await api.testAcmeProvider(provider.id, domain.trim());
      setResult({ ok: true, text: t("acme.testOk", { zone: found.zone }) });
    } catch (err) {
      setResult({ ok: false, text: apiErrorText(err) ?? t("acme.testFailed") });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal open onClose={onClose} title={t("acme.testTitle", { name: provider.name })}>
      <form className={s.dialog} onSubmit={submit}>
        <p className={rw.hint}>{t("acme.testIntro")}</p>
        <input
          className={`${rw.inp} ${rw.mono}`}
          value={domain}
          autoFocus
          spellCheck={false}
          placeholder="dns.example.com"
          aria-label={t("acme.domains")}
          onChange={(e) => setDomain(e.target.value)}
        />
        {result ? (
          <p className={result.ok ? s.testOk : s.formError} role="status">
            {result.text}
          </p>
        ) : null}
        <div className={s.dialogActions}>
          <button type="button" className={rw.btnGhost} onClick={onClose}>
            {t("acme.close")}
          </button>
          <button type="submit" className={rw.btn} disabled={busy || !domain.trim()}>
            {busy ? t("acme.testing") : t("acme.test")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
