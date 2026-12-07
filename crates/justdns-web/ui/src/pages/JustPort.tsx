import { useCallback, useEffect, useId, useMemo, useState, type FormEvent } from "react";
import { NavLink } from "react-router-dom";

import {
  CertBadge,
  CertPicker,
  dropCreatedOrder,
  linkToChoice,
  publicName as isPublicName,
  requestError,
  resolveCertChoice,
  useCertOptions,
  type CertChoice,
} from "../components/CertPicker";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import {
  api,
  apiErrorText,
  type PortEntry,
  type PortKind,
  type PortStatusView,
  type CertOptions,
  type PortView,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import styles from "./JustPort.module.css";

const STATUS_EVERY_MS = 30_000;
const SEARCH_FROM = 8;
const KIND_LETTER: Record<PortKind, string> = { web: "W", minecraft: "M", other: "S" };
const EMPTY: PortEntry = { name: "", kind: "web", target: "", enabled: true };

type Check = { state: "up" | "warn" | "none"; title: string; body: string };

/** Host and port shown in the flow for an `ip[:port]` or URL target. */
function shortTarget(target: string): string {
  return target.replace(/^https?:\/\//, "");
}

/** Port of an `ip:port` or `[v6]:port` target, if any. */
function portOf(target: string): string | null {
  const v6 = /^\[[^\]]+\]:(\d+)$/.exec(target);
  if (v6) return v6[1];
  const parts = target.split(":");
  return parts.length === 2 && /^\d+$/.test(parts[1]) ? parts[1] : null;
}

/** Entry without the HTTPS fields. */
function plain(entry: PortEntry): PortEntry {
  const { publicName: _p, certId: _c, acmeOrderId: _o, ...rest } = entry;
  return rest;
}

/** Domain to prefill from the chosen certificate: wildcard + short name, else its first name. */
function suggestDomain(choice: CertChoice, options: CertOptions | null, name: string): string {
  if (!options || choice === "" || choice === "new") return "";
  const id = choice.slice(2);
  const sans = choice.startsWith("o:")
    ? (options.orders.find((o) => o.id === id)?.domains ?? [])
    : (options.certs.find((c) => c.id === id)?.sans ??
      options.orders.map((o) => o.cert).find((c) => c?.id === id)?.sans ??
      []);
  const wild = sans.find((san) => san.startsWith("*."));
  if (wild && name) return `${name}.${wild.slice(2)}`;
  return sans.find((san) => !san.startsWith("*.") && san.includes(".")) ?? "";
}

function defaultProvider(options: CertOptions | null): string {
  return options?.providers[0]?.id ?? "";
}

/** IP of an `ip[:port]` target. */
function ipOf(target: string): string {
  const v6 = /^\[([^\]]+)\]/.exec(target);
  if (v6) return v6[1];
  return target.includes(":") && target.split(":").length === 2 ? target.split(":")[0] : target;
}

export function JustPort() {
  const { t } = useI18n();
  const { isAdmin, isPrimary } = useAuth();
  const canWrite = isAdmin && isPrimary;
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.justPort?.enabled ?? false;

  const [view, setView] = useState<PortView | null>(null);
  const [status, setStatus] = useState<PortStatusView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const { options: certOptions, reload: reloadCerts } = useCertOptions();

  const load = useCallback(
    (signal?: AbortSignal) =>
      api
        .justPort(signal)
        .then((next) => {
          setView(next);
          setError(null);
          return next;
        })
        .catch(() => {
          if (!signal?.aborted) setError(t("port.loadFailed"));
          return null;
        }),
    [t],
  );

  const loadStatus = useCallback((signal?: AbortSignal) => {
    api
      .justPortStatus(signal)
      .then(setStatus)
      .catch(() => {
        // Optional extra.
      });
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal).then((next) => {
      if (next && next.entries.length > 0) setSelected((current) => current ?? next.entries[0].name);
    });
    loadStatus(controller.signal);
    const timer = window.setInterval(() => {
      if (!document.hidden) loadStatus(controller.signal);
    }, STATUS_EVERY_MS);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [load, loadStatus]);

  const entries = useMemo(() => view?.entries ?? [], [view]);
  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle || entries.length < SEARCH_FROM) return entries;
    return entries.filter((e) => e.name.includes(needle) || e.target.toLowerCase().includes(needle));
  }, [entries, query]);
  const current = selected === null ? null : entries.find((e) => e.name === selected) ?? null;
  const creating = selected === null || current === null;
  const canCreate = canWrite && entries.length < (view?.maxEntries ?? 200);

  const afterSave = (name: string | null) => {
    void load().then((next) => {
      if (!next) return;
      const keep = name !== null && next.entries.some((e) => e.name === name);
      setSelected(keep ? name : (next.entries[0]?.name ?? null));
      loadStatus();
    });
  };

  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <h1 className={styles.title}>
          {t("port.title")}
          <InfoHint label={t("port.title")} text={t("port.hint")} />
        </h1>
        <p className={styles.lead}>{t("port.lead")}</p>
      </header>

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("port.moduleOff")}</p>
          <NavLink to="/module" className={styles.noticeLink}>
            {t("port.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {!canWrite && view ? (
        <p className={styles.readOnly}>{isAdmin ? t("port.followerOnly") : t("port.adminOnly")}</p>
      ) : null}

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      {view === null ? (
        !error ? <p className={styles.muted} role="status">{t("common.loading")}</p> : null
      ) : (
        <div className={styles.split}>
          <nav className={styles.side} aria-label={t("port.listLabel")}>
            {entries.length >= SEARCH_FROM ? (
              <input
                className={styles.input}
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("port.search")}
                aria-label={t("port.search")}
              />
            ) : null}
            {entries.length === 0 ? (
              <p className={styles.sideEmpty}>{t("port.empty")}</p>
            ) : (
              <ul className={styles.list}>
                {shown.map((entry) => (
                  <li key={entry.name}>
                    <button
                      type="button"
                      className={styles.item}
                      aria-current={entry.name === selected ? "true" : undefined}
                      onClick={() => setSelected(entry.name)}
                    >
                      <span className={styles.kindIcon} data-kind={entry.kind} aria-hidden="true">
                        {KIND_LETTER[entry.kind]}
                      </span>
                      <span className={styles.srOnly}>{t(`port.kind.${entry.kind}` as MessageKey)}</span>
                      <span className={styles.itemText}>
                        <span className={styles.itemName}>
                          {entry.name}.{view.domain}
                        </span>
                        <span className={styles.itemTarget}>
                          {entry.publicName ? `${entry.publicName} · ` : ""}
                          {shortTarget(entry.target)}
                        </span>
                      </span>
                      {entry.publicName ? (
                        <CertBadge link={entry} options={certOptions} names={[entry.publicName]} />
                      ) : null}
                      <ItemState entry={entry} status={status} conflict={view.conflicts.includes(entry.name)} />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {entries.length > 0 && shown.length === 0 ? (
              <p className={styles.sideEmpty} role="status">
                {t("port.noMatch")}
              </p>
            ) : null}
            {canCreate ? (
              <button
                type="button"
                className={styles.ghostButton}
                data-wide
                aria-current={creating ? "true" : undefined}
                onClick={() => setSelected(null)}
              >
                {t("port.new")}
              </button>
            ) : null}
          </nav>

          <Detail
            key={current ? JSON.stringify(current) : "new"}
            view={view}
            entry={current}
            status={status}
            canWrite={canWrite}
            canCreate={canCreate}
            moduleOn={moduleOn}
            certOptions={certOptions}
            onCertsChanged={reloadCerts}
            onSaved={afterSave}
          />
        </div>
      )}
    </div>
  );
}

function ItemState({
  entry,
  status,
  conflict,
}: {
  entry: PortEntry;
  status: PortStatusView | null;
  conflict: boolean;
}) {
  const { t } = useI18n();
  if (!entry.enabled) return <span className={styles.itemOff}>{t("port.off")}</span>;
  const reach = status?.reach[entry.name];
  const state = conflict || reach?.reachable === false ? "warn" : reach?.reachable ? "up" : "none";
  const label =
    state === "warn" ? t("port.state.warn") : state === "up" ? t("port.state.up") : t("port.state.unknown");
  return <span className={styles.dot} data-state={state} role="img" aria-label={label} title={label} />;
}

function Detail({
  view,
  entry,
  status,
  canWrite,
  canCreate,
  moduleOn,
  certOptions,
  onCertsChanged,
  onSaved,
}: {
  view: PortView;
  entry: PortEntry | null;
  status: PortStatusView | null;
  canWrite: boolean;
  canCreate: boolean;
  moduleOn: boolean;
  certOptions: CertOptions | null;
  onCertsChanged: () => void;
  onSaved: (name: string | null) => void;
}) {
  const { t, locale } = useI18n();
  const ids = useId();
  const [draft, setDraft] = useState<PortEntry>(entry ?? EMPTY);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const initialChoice = entry ? linkToChoice(entry) : "";
  const [certChoice, setCertChoice] = useState<CertChoice>(initialChoice);
  const [certProvider, setCertProvider] = useState("");
  const [suggested, setSuggested] = useState("");
  const shortName = draft.name.trim().toLowerCase().replace(/\.$/, "").replace(`.${view.domain}`, "");
  const isNew = entry === null;
  const editable = canWrite && (isNew ? canCreate : true);
  const tlsOn = draft.kind === "web" && certChoice !== "";
  const domain = (draft.publicName ?? "").trim().toLowerCase().replace(/\.$/, "");
  const dirty = isNew
    ? draft.name.trim() !== "" || draft.target.trim() !== ""
    : JSON.stringify(draft) !== JSON.stringify(entry) || certChoice !== initialChoice;
  const name =
    draft.name
      .trim()
      .toLowerCase()
      .replace(/\.$/, "")
      .replace(`.${view.domain}`, "") || t("port.namePlaceholder");
  const host = `${name}.${view.domain}`;
  const conflict = entry !== null && view.conflicts.includes(entry.name);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!editable || busy) return;
    if (tlsOn && !domain) {
      setProblem(t("port.publicNameMissing"));
      return;
    }
    if (tlsOn && certChoice === "new" && !isPublicName(domain)) {
      setProblem(t("certLink.requestLocal", { name: domain }));
      return;
    }
    setBusy(true);
    setProblem(null);
    // Empty = remove; absent keys would keep the stored HTTPS part.
    let body: PortEntry = { ...plain(draft), publicName: "" };
    let createdOrder: string | null = null;
    if (tlsOn) {
      try {
        // Check the entry before an order is placed.
        if (certChoice === "new") await api.checkPortEntry(isNew ? null : entry.name, { ...body, publicName: domain });
      } catch (error) {
        setProblem(apiErrorText(error) ?? t("port.saveFailed"));
        setBusy(false);
        return;
      }
      try {
        const resolved = await resolveCertChoice(certChoice, [domain], certProvider || defaultProvider(certOptions));
        createdOrder = resolved.createdOrder;
        body = { ...body, publicName: domain, ...resolved.link };
      } catch (err) {
        setProblem(t("certLink.requestFailed", { error: requestError(err) }));
        setBusy(false);
        return;
      }
    }
    try {
      const saved = isNew
        ? await api.createPortEntry(body)
        : await api.updatePortEntry(entry.name, body);
      if (certChoice === "new") onCertsChanged();
      onSaved(saved.name);
    } catch (error) {
      await dropCreatedOrder(createdOrder);
      setProblem(apiErrorText(error) ?? t("port.saveFailed"));
    } finally {
      setBusy(false);
    }
  };

  const chooseCert = (choice: CertChoice) => {
    setCertChoice(choice);
    if (choice === "") {
      setDraft((d) => plain(d));
      return;
    }
    // Prefill while the field is empty or still holds the last suggestion.
    const current = (draft.publicName ?? "").trim();
    if (!current || current === suggested) {
      const next = suggestDomain(choice, certOptions, shortName);
      setSuggested(next);
      setDraft((d) => ({ ...d, publicName: next }));
    }
  };

  const remove = async () => {
    if (!entry) return;
    setBusy(true);
    try {
      await api.deletePortEntry(entry.name);
      setConfirming(false);
      onSaved(null);
    } catch (error) {
      setProblem(apiErrorText(error) ?? t("port.saveFailed"));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  const kinds: { value: PortKind; label: string }[] = [
    { value: "web", label: t("port.kind.web") },
    { value: "minecraft", label: t("port.kind.minecraft") },
    { value: "other", label: t("port.kind.other") },
  ];

  const targetText = shortTarget(draft.target.trim()) || t(`port.targetExample.${draft.kind}` as MessageKey);
  const flow: Array<{ k: MessageKey; v: string; d: string; hl?: boolean }> =
    draft.kind === "web"
      ? [
          {
            k: "port.flow.input",
            v: tlsOn && domain ? `${host}/ · https://${domain}/` : `${host}/`,
            d: tlsOn ? t("port.flow.web.inputTls") : t("port.flow.web.input"),
          },
          tlsOn && domain
            ? { k: "port.flow.dns", v: t("port.flow.web.dnsTls"), d: t("port.flow.web.dnsBodyTls"), hl: true }
            : { k: "port.flow.dns", v: t("port.flow.web.dns"), d: t("port.flow.web.dnsBody"), hl: true },
          {
            k: "port.flow.target",
            v: targetText,
            d: tlsOn && domain ? t("port.flow.web.targetTls") : t("port.flow.web.target"),
          },
        ]
      : draft.kind === "minecraft"
        ? [
            { k: "port.flow.input", v: host, d: t("port.flow.mc.input") },
            {
              k: "port.flow.dns",
              v: t("port.flow.mc.dns"),
              d: t("port.flow.mc.dnsBody", { port: portOf(draft.target.trim()) ?? "25565" }),
              hl: true,
            },
            { k: "port.flow.target", v: targetText, d: t("port.flow.mc.target") },
          ]
        : [
            {
              k: "port.flow.input",
              v: portOf(draft.target.trim()) ? `${host}:${portOf(draft.target.trim())}` : host,
              d: t("port.flow.other.input"),
            },
            { k: "port.flow.dns", v: t("port.flow.other.dns"), d: t("port.flow.other.dnsBody"), hl: true },
            { k: "port.flow.target", v: targetText, d: t("port.flow.other.target") },
          ];

  const checks: Check[] = [];
  if (entry) {
    const nf = new Intl.NumberFormat(locale);
    const pointsTo = entry.kind === "web" ? (view.serverIpv4 || view.serverIpv6) : ipOf(entry.target);
    checks.push(
      !moduleOn || !entry.enabled
        ? { state: "none", title: t("port.check.name"), body: t("port.check.nameOff") }
        : conflict
          ? { state: "warn", title: t("port.check.name"), body: t("port.check.nameConflict") }
          : entry.kind === "web" && !view.listening
            ? { state: "warn", title: t("port.check.name"), body: t("port.check.nameNoListener") }
            : entry.kind === "web" && !pointsTo
              ? { state: "warn", title: t("port.check.name"), body: t("port.check.nameNoIp") }
              : { state: "up", title: t("port.check.name"), body: t("port.check.nameOk", { ip: pointsTo }) },
    );
    const reach = status?.reach[entry.name];
    checks.push(
      !entry.enabled
        ? { state: "none", title: t("port.check.target"), body: t("port.check.nameOff") }
        : reach === undefined
          ? { state: "none", title: t("port.check.target"), body: t("port.check.pending") }
          : reach.reachable === null
            ? { state: "none", title: t("port.check.target"), body: t("port.check.noPort") }
            : reach.reachable
              ? {
                  state: "up",
                  title: t("port.check.target"),
                  body: t("port.check.targetOk", { ms: nf.format(reach.latencyMs ?? 0) }),
                }
              : { state: "warn", title: t("port.check.target"), body: t("port.check.targetDown") },
    );
    const cluster = status?.cluster;
    checks.push(
      !cluster
        ? { state: "none", title: t("port.check.cluster"), body: t("port.check.single") }
        : cluster.same === cluster.nodes
          ? {
              state: "up",
              title: t("port.check.cluster"),
              body: t("port.check.clusterOk", { same: cluster.same, nodes: cluster.nodes }),
            }
          : {
              state: "warn",
              title: t("port.check.cluster"),
              body: t("port.check.clusterBehind", { same: cluster.same, nodes: cluster.nodes }),
            },
    );
  }

  const testable = entry !== null && entry.kind === "web" && entry.enabled && moduleOn && view.listening;

  return (
    <section className={styles.detail} aria-labelledby={`${ids}-title`}>
      <form onSubmit={save} className={styles.form}>
        <div className={styles.detailHead}>
          <div className={styles.detailTitle}>
            <span className={styles.chip} data-kind={draft.kind}>
              {t(`port.kind.${draft.kind}` as MessageKey)}
            </span>
            <h2 id={`${ids}-title`} className={styles.big}>
              {isNew && !draft.name.trim() ? (
                t("port.newTitle")
              ) : (
                <>
                  {name}
                  <span className={styles.bigSuffix}>.{view.domain}</span>
                </>
              )}
            </h2>
          </div>
          {!isNew ? (
            <label className={styles.activeToggle}>
              <span aria-hidden="true">{t("port.active")}</span>
              <Toggle
                checked={draft.enabled}
                onChange={(next) => setDraft({ ...draft, enabled: next })}
                label={t("port.active")}
                disabled={!editable}
              />
            </label>
          ) : null}
        </div>

        <div className={styles.fields}>
          <div className={styles.field}>
            <label htmlFor={`${ids}-name`} className={styles.label}>
              {t("port.name")}
            </label>
            <div className={styles.suffixWrap}>
              <input
                id={`${ids}-name`}
                className={styles.input}
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                placeholder={t("port.namePlaceholder")}
                autoComplete="off"
                spellCheck={false}
                maxLength={63}
                required
                readOnly={!editable}
                aria-describedby={`${ids}-suffix`}
              />
              <span id={`${ids}-suffix`} className={styles.suffix}>
                .{view.domain}
              </span>
            </div>
          </div>
          <div className={styles.field}>
            <label htmlFor={`${ids}-target`} className={styles.label}>
              {draft.kind === "web" ? t("port.targetWeb") : t("port.targetAddr")}
            </label>
            <input
              id={`${ids}-target`}
              className={`${styles.input} ${styles.mono}`}
              value={draft.target}
              onChange={(e) => setDraft({ ...draft, target: e.target.value })}
              placeholder={t(`port.targetExample.${draft.kind}` as MessageKey)}
              autoComplete="off"
              spellCheck={false}
              maxLength={512}
              required
              readOnly={!editable}
            />
          </div>
        </div>

        <div className={styles.block}>
          <h3 className={styles.sect}>{t("port.kind")}</h3>
          {editable ? (
            <Seg
              options={kinds}
              value={draft.kind}
              onChange={(kind) => {
                if (kind !== "web") {
                  setCertChoice("");
                  setDraft({ ...plain(draft), kind });
                } else setDraft({ ...draft, kind });
              }}
              ariaLabel={t("port.kind")}
            />
          ) : null}
          <p className={styles.kindHint} data-tone={draft.kind === "other" ? "warn" : undefined}>
            {t(`port.kindHint.${draft.kind}` as MessageKey)}
          </p>
        </div>

        {draft.kind === "web" && (certOptions || !editable) ? (
          <div className={styles.block}>
            <h3 className={styles.sect}>{t("port.https.title")}</h3>
            <p className={styles.kindHint}>{t("port.https.hint", { host })}</p>
            {editable ? (
              <CertPicker
                options={certOptions}
                names={domain.includes(".") ? [domain] : []}
                value={certChoice}
                onChange={chooseCert}
                providerId={certProvider || defaultProvider(certOptions)}
                onProvider={setCertProvider}
                busy={busy}
                showUnavailable
                requestAlways
                infoText={t("port.https.info")}
              />
            ) : entry?.publicName ? (
              <p className={styles.kindHint}>
                <CertBadge link={entry} options={certOptions} names={[entry.publicName]} /> https://{entry.publicName}/
              </p>
            ) : (
              <p className={styles.kindHint}>{t("port.https.none")}</p>
            )}
            {editable && tlsOn ? (
              <div className={styles.field}>
                <label htmlFor={`${ids}-public`} className={styles.label}>
                  {t("port.publicName")}
                </label>
                <input
                  id={`${ids}-public`}
                  className={`${styles.input} ${styles.mono}`}
                  value={draft.publicName ?? ""}
                  onChange={(e) => setDraft({ ...draft, publicName: e.target.value })}
                  placeholder={t("port.publicNamePlaceholder")}
                  autoComplete="off"
                  spellCheck={false}
                  maxLength={253}
                  aria-invalid={problem !== null && !domain ? true : undefined}
                  aria-describedby={`${ids}-public-hint`}
                />
                <p id={`${ids}-public-hint`} className={styles.kindHint}>
                  {t("port.publicNameHint")}
                </p>
              </div>
            ) : null}
          </div>
        ) : null}

        <div className={styles.block}>
          <h3 className={styles.sect}>{t("port.flow.title")}</h3>
          <ol className={styles.flow}>
            {flow.map((step, index) => (
              <li key={step.k} className={styles.step} data-hl={step.hl || undefined}>
                <span className={styles.stepK}>
                  {index + 1} · {t(step.k)}
                </span>
                <span className={styles.stepV}>{step.v}</span>
                <span className={styles.stepD}>{step.d}</span>
              </li>
            ))}
          </ol>
        </div>

        {checks.length > 0 ? (
          <div className={styles.block}>
            <h3 className={styles.sect}>{t("port.check.title")}</h3>
            <ul className={styles.checks}>
              {checks.map((check) => (
                <li key={check.title} className={styles.check}>
                  <span className={styles.dot} data-state={check.state} aria-hidden="true" />
                  <span>
                    <strong>{check.title}</strong>
                    <span className={styles.checkBody}>{check.body}</span>
                  </span>
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        {problem ? (
          <p className={styles.banner} role="alert">
            {problem}
          </p>
        ) : null}

        <div className={styles.foot}>
          {!isNew && canWrite ? (
            <button
              type="button"
              className={styles.dangerButton}
              onClick={() => setConfirming(true)}
              disabled={busy}
            >
              {t("port.delete")}
            </button>
          ) : (
            <span />
          )}
          <div className={styles.footRight}>
            {testable ? (
              <a
                className={styles.ghostButton}
                href={
                  entry.publicName && (entry.certId || entry.acmeOrderId)
                    ? `https://${entry.publicName}/`
                    : `http://${entry.name}.${view.domain}/`
                }
                target="_blank"
                rel="noreferrer noopener"
              >
                {t("port.test")}
                <span aria-hidden="true">↗</span>
                <span className={styles.srOnly}>{t("port.newTab")}</span>
              </a>
            ) : null}
            {editable ? (
              <button type="submit" className={styles.primaryButton} disabled={busy || !dirty}>
                {isNew ? t("port.create") : t("port.save")}
              </button>
            ) : null}
          </div>
        </div>
      </form>

      {confirming && entry ? (
        <ConfirmDialog
          title={t("port.confirmTitle")}
          body={t("port.confirmBody", { name: `${entry.name}.${view.domain}` })}
          confirmLabel={t("port.delete")}
          cancelLabel={t("port.cancel")}
          busy={busy}
          onConfirm={() => void remove()}
          onCancel={() => setConfirming(false)}
        />
      ) : null}
    </section>
  );
}
