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
  type Group,
  type PortEntry,
  type PortKind,
  type ProxySettings,
  type PortStatusView,
  type CertOptions,
  type LocalCaView,
  type PortView,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import styles from "./JustPort.module.css";
import { ProxyEditor, withDefaults } from "./JustPortProxy";

const STATUS_EVERY_MS = 30_000;
const SEARCH_FROM = 8;
const KIND_LETTER: Record<PortKind, string> = { web: "W", minecraft: "M", other: "S" };
const EMPTY: PortEntry = { name: "", kind: "web", target: "", enabled: true };

type Check = { state: "up" | "warn" | "none"; title: string; body: string };

/** Host and port of an `ip[:port]` or URL target, without the scheme. */
function shortTarget(target: string): string {
  return target.replace(/^https?:\/\//, "");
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
  const [groups, setGroups] = useState<Group[] | null>(null);
  const [localCa, setLocalCa] = useState<LocalCaView | null>(null);
  const loadCa = useCallback((signal?: AbortSignal) => {
    api
      .localCa(signal)
      .then(setLocalCa)
      .catch(() => {
        // Older server: no local HTTPS.
      });
  }, []);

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
    loadCa(controller.signal);
    api
      .clients(controller.signal)
      .then((clients) => setGroups(clients.groups))
      .catch(() => {
        // Groups only for the access list.
      });
    const timer = window.setInterval(() => {
      if (document.hidden) return;
      loadStatus(controller.signal);
      loadCa(controller.signal);
    }, STATUS_EVERY_MS);
    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [load, loadStatus, loadCa]);

  const entries = useMemo(() => view?.entries ?? [], [view]);
  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle || entries.length < SEARCH_FROM) return entries;
    return entries.filter((e) => e.name.includes(needle) || e.target.toLowerCase().includes(needle));
  }, [entries, query]);
  const current = selected === null ? null : entries.find((e) => e.name === selected) ?? null;
  const creating = selected === null || current === null;
  const canCreate = canWrite && entries.length < (view?.maxEntries ?? 200);

  // Bumped per save: the form starts fresh even when the entry looks the same.
  const [saves, setSaves] = useState(0);
  const afterSave = (name: string | null) => {
    setSaves((n) => n + 1);
    void load().then((next) => {
      if (!next) return;
      const keep = name !== null && next.entries.some((e) => e.name === name);
      setSelected(keep ? name : (next.entries[0]?.name ?? null));
      loadStatus();
      loadCa();
    });
  };
  const showCa = localCa?.available === true && (localCa.ca !== null || entries.some((e) => e.localTls));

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
                          {entry.publicName ? `${entry.publicName} · ` : entry.localTls ? "HTTPS · " : ""}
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
            key={`${saves}:${current ? JSON.stringify(current) : "new"}`}
            view={view}
            entry={current}
            status={status}
            canWrite={canWrite}
            canCreate={canCreate}
            moduleOn={moduleOn}
            certOptions={certOptions}
            groups={groups}
            localCa={localCa}
            onCertsChanged={reloadCerts}
            onSaved={afterSave}
          />
        </div>
      )}

      {view !== null && showCa && localCa ? (
        <LocalCaPanel ca={localCa} canWrite={canWrite} onChanged={setLocalCa} />
      ) : null}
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
  groups,
  localCa,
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
  groups: Group[] | null;
  localCa: LocalCaView | null;
  onCertsChanged: () => void;
  onSaved: (name: string | null) => void;
}) {
  const { t, locale } = useI18n();
  const ids = useId();
  const [draft, setDraft] = useState<PortEntry>(entry ? { ...entry, localTls: entry.localTls === true } : EMPTY);
  const [proxy, setProxy] = useState<ProxySettings>(() => withDefaults(entry?.proxy));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const initialChoice = entry ? linkToChoice(entry) : "";
  const [certChoice, setCertChoice] = useState<CertChoice>(initialChoice);
  const [certProvider, setCertProvider] = useState("");
  const [suggested, setSuggested] = useState("");
  const [openAs, setOpenAs] = useState<"lan" | "domain">(entry?.publicName ? "domain" : "lan");
  const shortName = draft.name.trim().toLowerCase().replace(/\.$/, "").replace(`.${view.domain}`, "");
  const isNew = entry === null;
  const editable = canWrite && (isNew ? canCreate : true);
  const asDomain = draft.kind === "web" && openAs === "domain";
  const tlsOn = asDomain && certChoice !== "";
  const localOn = draft.kind === "web" && openAs === "lan" && draft.localTls === true;
  const proxied = asDomain || localOn;
  const domain = (draft.publicName ?? "").trim().toLowerCase().replace(/\.$/, "");
  const initialProxy = useMemo(() => JSON.stringify(withDefaults(entry?.proxy)), [entry]);
  const dirty = isNew
    ? draft.name.trim() !== "" || draft.target.trim() !== ""
    : JSON.stringify(draft) !== JSON.stringify({ ...entry, localTls: entry.localTls === true }) ||
      certChoice !== initialChoice ||
      JSON.stringify(proxy) !== initialProxy;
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
    if (asDomain && certChoice === "") {
      setProblem(t("port.certMissing"));
      return;
    }
    if (tlsOn && !domain) {
      setProblem(t("port.publicNameMissing"));
      return;
    }
    if (tlsOn && certChoice === "new" && !isPublicName(domain)) {
      setProblem(t("certLink.requestLocal", { name: domain }));
      return;
    }
    if (
      proxied &&
      proxy.auth.mode === "basic" &&
      !proxy.auth.basicPassword &&
      !proxy.auth.basicPasswordSet
    ) {
      setProblem(t("port.px.login.missingPassword"));
      return;
    }
    setBusy(true);
    setProblem(null);
    // Empty = remove; absent keys would keep the stored HTTPS part.
    const { basicPasswordSet: _set, ...auth } = proxy.auth;
    const rules = (list: ProxySettings["requestHeaders"]) =>
      list
        .filter((rule) => rule.name.trim() !== "")
        .map((rule) => (rule.remove ? { name: rule.name.trim(), remove: true } : { ...rule, name: rule.name.trim() }));
    let body: PortEntry = {
      ...plain(draft),
      publicName: "",
      localTls: localOn,
      // Proxy settings only apply when proxied; plain LAN mode keeps the stored ones.
      ...(proxied
        ? {
            proxy: {
              ...proxy,
              auth,
              requestHeaders: rules(proxy.requestHeaders),
              responseHeaders: rules(proxy.responseHeaders),
            },
          }
        : draft.kind === "web"
          ? {}
          : { proxy: null }),
    };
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

  const chooseOpen = (next: "lan" | "domain") => {
    setOpenAs(next);
    if (next === "lan") {
      setCertChoice("");
      setDraft((d) => plain(d));
    } else if (entry?.publicName && certChoice === "") {
      // Back to the stored domain and certificate.
      setCertChoice(initialChoice);
      setDraft((d) => ({
        ...d,
        publicName: entry.publicName,
        certId: entry.certId,
        acmeOrderId: entry.acmeOrderId,
      }));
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

  const nf = new Intl.NumberFormat(locale);
  const reach = entry ? status?.reach[entry.name] : undefined;
  const live: Check | null =
    entry === null
      ? null
      : !entry.enabled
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
              : { state: "warn", title: t("port.check.target"), body: t("port.check.targetDown") };

  const checks: Check[] = [];
  if (entry?.localTls && entry.kind === "web" && localCa !== null) {
    const leaf = localCa?.leaves.find((l) => l.host === `${entry.name}.${view.domain}`);
    const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium" });
    checks.push(
      localCa.ca === null
        ? { state: "warn", title: t("port.check.local"), body: t(localCa.broken ? "port.check.localBroken" : "port.check.localNoCa") }
        : leaf
          ? {
              state: "up",
              title: t("port.check.local"),
              body: t("port.check.localOk", { date: date.format(new Date(leaf.notAfterMs)) }),
            }
          : { state: "none", title: t("port.check.local"), body: t("port.check.localPending") },
    );
  }
  if (entry) {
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
  const step = (n: number) => (
    <span className={styles.qNum} aria-hidden="true">
      {n}
    </span>
  );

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
            <span className={styles.label}>{t("port.kind")}</span>
            {editable ? (
              <Seg
                options={kinds}
                value={draft.kind}
                onChange={(kind) => {
                  if (kind !== "web") {
                    setCertChoice("");
                    setOpenAs("lan");
                    setDraft({ ...plain(draft), kind });
                  } else setDraft({ ...draft, kind });
                }}
                ariaLabel={t("port.kind")}
              />
            ) : (
              <span className={styles.kindHint}>{t(`port.kind.${draft.kind}` as MessageKey)}</span>
            )}
          </div>
        </div>
        {draft.kind !== "web" ? (
          <p className={styles.kindHint} data-tone={draft.kind === "other" ? "warn" : undefined}>
            {t(`port.kindHint.${draft.kind}` as MessageKey)}
          </p>
        ) : null}

        <div className={styles.q}>
          {step(1)}
          <div className={styles.qBody}>
            <label htmlFor={`${ids}-target`} className={styles.qTitle}>
              {t("port.q.target")}
            </label>
            <div className={styles.inline}>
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
                aria-describedby={`${ids}-target-hint`}
              />
              {live ? (
                <span className={styles.live}>
                  <span className={styles.dot} data-state={live.state} aria-hidden="true" />
                  {live.body}
                </span>
              ) : null}
            </div>
            <span id={`${ids}-target-hint`} className={styles.kindHint}>
              {draft.kind === "web" ? t("port.targetWeb") : t("port.targetAddr")}
            </span>
            {draft.kind === "web" && /^https:\/\//i.test(draft.target.trim()) ? (
              <div className={styles.localRow}>
                <label className={styles.activeToggle}>
                  <span aria-hidden="true">{t("port.px.verify")}</span>
                  <Toggle
                    checked={proxy.verifyTls}
                    onChange={(verifyTls) => setProxy({ ...proxy, verifyTls })}
                    label={t("port.px.verify")}
                    disabled={!editable}
                    describedBy={`${ids}-verify-hint`}
                  />
                </label>
                <p id={`${ids}-verify-hint`} className={styles.kindHint}>
                  {t("port.px.verifyBody")}
                </p>
              </div>
            ) : null}
          </div>
        </div>

        {draft.kind === "web" ? (
          <div className={styles.q}>
            {step(2)}
            <div className={styles.qBody}>
              <h3 className={styles.qTitle}>{t("port.q.open")}</h3>
              <div className={styles.choices} role="radiogroup" aria-label={t("port.q.open")}>
                <button
                  type="button"
                  role="radio"
                  className={styles.choice}
                  aria-checked={openAs === "lan"}
                  onClick={() => chooseOpen("lan")}
                  disabled={!editable}
                >
                  <strong>{t("port.open.lan")}</strong>
                  <span className={styles.mono}>
                    {localOn ? "https" : "http"}://{host}/
                  </span>
                  <span>{localOn ? t("port.local.body") : t("port.open.lanBody")}</span>
                </button>
                <button
                  type="button"
                  role="radio"
                  className={styles.choice}
                  aria-checked={openAs === "domain"}
                  onClick={() => chooseOpen("domain")}
                  disabled={!editable || (!certOptions && !entry?.publicName)}
                >
                  <strong>{t("port.open.domain")}</strong>
                  <span className={styles.mono}>https://{domain || t("port.publicNamePlaceholder")}/</span>
                  <span>{t("port.open.domainBody")}</span>
                </button>
              </div>
              {editable && !certOptions && !entry?.publicName ? (
                <span className={styles.kindHint}>{t("port.open.noCerts")}</span>
              ) : null}
              {openAs === "lan" && (editable ? localCa?.available || draft.localTls === true : entry?.localTls) ? (
                <div className={styles.localRow}>
                  <label className={styles.activeToggle}>
                    <span aria-hidden="true">{t("port.local.toggle")}</span>
                    <Toggle
                      checked={draft.localTls === true}
                      onChange={(next) => setDraft({ ...draft, localTls: next })}
                      label={t("port.local.toggle")}
                      disabled={!editable}
                      describedBy={localOn ? `${ids}-local-hint` : undefined}
                    />
                  </label>
                  {localOn ? (
                    <p id={`${ids}-local-hint`} className={styles.kindHint}>
                      {t("port.local.trust")}
                    </p>
                  ) : null}
                </div>
              ) : null}
              {asDomain ? (
                editable ? (
                  <>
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
                    {tlsOn ? (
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
                  </>
                ) : entry?.publicName ? (
                  <p className={styles.kindHint}>
                    <CertBadge link={entry} options={certOptions} names={[entry.publicName]} /> https://{entry.publicName}/
                  </p>
                ) : null
              ) : null}
            </div>
          </div>
        ) : null}

        {proxied ? (
          <div className={styles.q}>
            {step(3)}
            <div className={styles.qBody}>
              <h3 className={styles.qTitle}>{t("port.q.proxy")}</h3>
              <ProxyEditor value={proxy} onChange={setProxy} groups={groups} editable={editable} />
            </div>
          </div>
        ) : null}

        {checks.length > 0 ? (
          <ul className={styles.checks} aria-label={t("port.check.title")}>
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
                    : `${entry.localTls ? "https" : "http"}://${entry.name}.${view.domain}/`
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

/** The local CA: state, download, renewal, issued leaves. */
function LocalCaPanel({
  ca,
  canWrite,
  onChanged,
}: {
  ca: LocalCaView;
  canWrite: boolean;
  onChanged: (next: LocalCaView) => void;
}) {
  const { t, locale } = useI18n();
  const ids = useId();
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium" });
  const now = Date.now();
  const root = ca.ca;
  const expired = root !== null && root.notAfterMs <= now;
  const expiring = root !== null && !expired && root.notAfterMs - now < 365 * 86_400_000;

  const rotate = async () => {
    setBusy(true);
    setProblem(null);
    try {
      onChanged(await api.rotateLocalCa());
      setConfirming(false);
    } catch (error) {
      setProblem(apiErrorText(error) ?? t("port.ca.failed"));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className={`${styles.detail} ${styles.caPanel}`} aria-labelledby={`${ids}-title`}>
      <h2 id={`${ids}-title`} className={styles.qTitle}>
        {t("port.ca.title")}
      </h2>
      <p className={styles.kindHint}>{t("port.ca.lead")}</p>
      {root === null ? (
        <div className={styles.foot}>
          <p className={styles.kindHint} data-tone={ca.broken ? "warn" : undefined}>
            {ca.broken ? t("port.ca.broken") : t("port.ca.none")}
          </p>
          {canWrite ? (
            <button type="button" className={styles.primaryButton} onClick={() => void rotate()} disabled={busy}>
              {ca.broken ? t("port.ca.rotate") : t("port.ca.create")}
            </button>
          ) : null}
        </div>
      ) : (
        <>
          {expired || expiring ? (
            <p className={styles.banner} role="alert">
              {expired ? t("port.ca.expired") : t("port.ca.expiring", { date: date.format(new Date(root.notAfterMs)) })}
            </p>
          ) : null}
          <dl className={styles.caFacts}>
            <dt>{t("port.ca.subject")}</dt>
            <dd>{root.subject}</dd>
            <dt>{t("port.ca.validUntil")}</dt>
            <dd>{date.format(new Date(root.notAfterMs))}</dd>
            <dt>{t("port.ca.fingerprint")}</dt>
            <dd className={styles.mono}>{root.fingerprint}</dd>
          </dl>
          <div className={styles.foot}>
            <div className={styles.footRight}>
              <a className={styles.primaryButton} href="/api/justport/local-ca/justdns-ca.crt" download>
                {t("port.ca.download")}
              </a>
              <a className={styles.ghostButton} href="/api/justport/local-ca/justdns-ca.pem" download>
                {t("port.ca.downloadPem")}
              </a>
            </div>
            {canWrite ? (
              <button type="button" className={styles.dangerButton} onClick={() => setConfirming(true)} disabled={busy}>
                {t("port.ca.rotate")}
              </button>
            ) : null}
          </div>
          <details className={styles.caInstall}>
            <summary>{t("port.ca.install")}</summary>
            <ul>
              <li>{t("port.ca.install.windows")}</li>
              <li>{t("port.ca.install.mac")}</li>
              <li>{t("port.ca.install.ios")}</li>
              <li>{t("port.ca.install.android")}</li>
              <li>{t("port.ca.install.linux")}</li>
              <li>{t("port.ca.install.firefox")}</li>
            </ul>
          </details>
          <h3 className={styles.label}>{t("port.ca.leaves")}</h3>
          {ca.leaves.length === 0 ? (
            <p className={styles.kindHint}>{t("port.ca.noLeaves")}</p>
          ) : (
            <ul className={styles.caLeaves}>
              {ca.leaves.map((leaf) => (
                <li key={leaf.host}>
                  <span className={styles.mono}>{leaf.host}</span>
                  <span>{date.format(new Date(leaf.notAfterMs))}</span>
                </li>
              ))}
            </ul>
          )}
          <p className={styles.kindHint}>{t("port.ca.lifetime", { days: ca.maxLeafDays })}</p>
        </>
      )}
      {problem ? (
        <p className={styles.banner} role="alert">
          {problem}
        </p>
      ) : null}
      {confirming ? (
        <ConfirmDialog
          title={t("port.ca.rotateTitle")}
          body={t("port.ca.rotateBody")}
          confirmLabel={t("port.ca.rotate")}
          cancelLabel={t("port.ca.cancel")}
          busy={busy}
          onConfirm={() => void rotate()}
          onCancel={() => setConfirming(false)}
        />
      ) : null}
    </section>
  );
}
