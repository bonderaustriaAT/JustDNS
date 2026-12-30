import { useEffect, useId, useRef, useState, type ReactNode } from "react";

import { Seg } from "../components/Seg";
import { Toggle } from "../components/Toggle";
import { api, type Group, type HeaderSetting, type ProxyAuthMode, type ProxySettings, type SecurityHeader } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./JustPort.module.css";

export const DEFAULT_PROXY: ProxySettings = {
  hostTarget: false,
  verifyTls: false,
  websocket: true,
  requestHeaders: [],
  responseHeaders: [],
  securityHeaders: [],
  responseTimeoutSecs: 120,
  idleTimeoutSecs: 300,
  maxBodyMb: 0,
  access: { networks: [], groups: [] },
  auth: { mode: "off" },
  backends: [],
  lbStrategy: "round_robin",
  rateLimitPerIp: 0,
  rateLimitTotal: 0,
  pathRoutes: [],
  forceHttps: false,
  redirectDomains: [],
  cacheEnabled: false,
  cacheMaxTtlSecs: 0,
  cacheMaxBodyKb: 0,
};

const PRIVATE_NETS = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "fc00::/7"];

const PRESETS: { id: SecurityHeader; label: string }[] = [
  { id: "hsts", label: "Strict-Transport-Security" },
  { id: "frame", label: "X-Frame-Options" },
  { id: "referrer", label: "Referrer-Policy" },
  { id: "nosniff", label: "X-Content-Type-Options" },
  { id: "csp", label: "Content-Security-Policy" },
];

/** Stored settings filled up to the full shape. */
export function withDefaults(proxy: ProxySettings | null | undefined): ProxySettings {
  return {
    ...DEFAULT_PROXY,
    ...proxy,
    access: { ...DEFAULT_PROXY.access, ...proxy?.access },
    auth: { ...DEFAULT_PROXY.auth, ...proxy?.auth },
  };
}

type Row = "access" | "login" | "request" | "response" | "conn" | "ratelimit" | "pathroutes" | "redirects" | "cache";

export function ProxyEditor({
  value,
  onChange,
  groups,
  editable,
}: {
  value: ProxySettings;
  onChange: (next: ProxySettings) => void;
  groups: Group[] | null;
  editable: boolean;
}) {
  const { t } = useI18n();
  const ids = useId();
  const [open, setOpen] = useState<Row | null>(null);
  const set = (patch: Partial<ProxySettings>) => onChange({ ...value, ...patch });
  const ownRules = (n: number) => (n > 0 ? t("port.px.sumRules", { n }) : "");
  const join = (...parts: string[]) => parts.filter(Boolean).join(", ");

  const accessOpen = value.access.networks.length === 0 && value.access.groups.length === 0;
  const groupNames = value.access.groups.map((id) => groups?.find((g) => g.id === id)?.name ?? id);
  const rows: { id: Row; title: string; summary: string; body: ReactNode }[] = [
    {
      id: "access",
      title: t("port.px.access"),
      summary: accessOpen ? t("port.px.access.all") : join(...value.access.networks, ...groupNames),
      // Bodies stay mounted: half-typed input survives closing a row.
      body: <AccessEditor value={value} set={set} groups={groups} editable={editable} />,
    },
    {
      id: "login",
      title: t("port.px.login"),
      summary:
        value.auth.mode === "justdns"
          ? join(t("port.px.login.justdns"), (value.auth.users ?? []).join(", ") || t("port.px.login.sumAll"))
          : value.auth.mode === "basic"
            ? join(t("port.px.login.basic"), value.auth.basicUser ?? "")
            : t("port.px.login.off"),
      body: <LoginEditor value={value} set={set} editable={editable} />,
    },
    {
      id: "request",
      title: t("port.px.request"),
      summary: join(
        value.hostTarget ? t("port.px.sumHostTarget") : t("port.px.sumHostDomain"),
        ownRules(value.requestHeaders.length),
      ),
      body: (
        <div className={styles.stack}>
          <div className={styles.field}>
            <span className={styles.label}>{t("port.px.host")}</span>
            {editable ? (
              <Seg
                options={[
                  { value: "domain", label: t("port.px.host.domain") },
                  { value: "target", label: t("port.px.host.target") },
                ]}
                value={value.hostTarget ? "target" : "domain"}
                onChange={(next) => set({ hostTarget: next === "target" })}
                ariaLabel={t("port.px.host")}
              />
            ) : null}
            <span className={styles.kindHint}>{t("port.px.hostHint")}</span>
          </div>
          <Rules
            rules={value.requestHeaders}
            onChange={(requestHeaders) => set({ requestHeaders })}
            editable={editable}
          />
        </div>
      ),
    },
    {
      id: "response",
      title: t("port.px.response"),
      summary:
        join(
          ...PRESETS.filter((p) => value.securityHeaders.includes(p.id)).map((p) => p.label),
          ownRules(value.responseHeaders.length),
        ) || t("port.px.sumNone"),
      body: (
        <div className={styles.stack}>
          <div className={styles.chips} role="group" aria-label={t("port.px.presets")}>
            {PRESETS.map((preset) => {
              const on = value.securityHeaders.includes(preset.id);
              return (
                <button
                  key={preset.id}
                  type="button"
                  className={styles.chipToggle}
                  aria-pressed={on}
                  disabled={!editable}
                  onClick={() =>
                    set({
                      securityHeaders: on
                        ? value.securityHeaders.filter((id) => id !== preset.id)
                        : [...value.securityHeaders, preset.id],
                    })
                  }
                >
                  {preset.label}
                </button>
              );
            })}
          </div>
          <p className={styles.kindHint}>{t("port.px.responseHint")}</p>
          <Rules
            rules={value.responseHeaders}
            onChange={(responseHeaders) => set({ responseHeaders })}
            editable={editable}
          />
        </div>
      ),
    },
    {
      id: "conn",
      title: t("port.px.conn"),
      summary: join(
        value.websocket ? t("port.px.sumWsOn") : t("port.px.sumWsOff"),
        value.verifyTls ? t("port.px.sumVerifyOn") : t("port.px.sumVerifyOff"),
        value.responseTimeoutSecs === DEFAULT_PROXY.responseTimeoutSecs &&
          value.idleTimeoutSecs === DEFAULT_PROXY.idleTimeoutSecs &&
          value.maxBodyMb === 0
          ? t("port.px.sumLimitsDefault")
          : t("port.px.sumLimitsOwn"),
      ),
      body: <ConnEditor value={value} set={set} editable={editable} />,
    },
    {
      id: "ratelimit",
      title: t("port.px.ratelimit"),
      summary:
        (value.rateLimitPerIp ?? 0) > 0 || (value.rateLimitTotal ?? 0) > 0
          ? t("port.px.ratelimit.on")
          : t("port.px.ratelimit.off"),
      body: <RateLimitEditor value={value} set={set} editable={editable} />,
    },
    {
      id: "pathroutes",
      title: t("port.px.pathroutes"),
      summary:
        (value.pathRoutes ?? []).length > 0
          ? t("port.px.pathroutes.count", { n: (value.pathRoutes ?? []).length })
          : t("port.px.pathroutes.none"),
      body: <PathRoutesEditor value={value} set={set} editable={editable} />,
    },
    {
      id: "redirects",
      title: t("port.px.redirects"),
      summary: join(
        value.forceHttps ? t("port.px.redirects.httpsOn") : t("port.px.redirects.httpsOff"),
        (value.redirectDomains ?? []).length > 0
          ? t("port.px.redirects.domains", { n: (value.redirectDomains ?? []).length })
          : "",
      ),
      body: <RedirectsEditor value={value} set={set} editable={editable} />,
    },
    {
      id: "cache",
      title: t("port.px.cache"),
      summary: value.cacheEnabled ? t("port.px.cache.on") : t("port.px.cache.off"),
      body: <CacheEditor value={value} set={set} editable={editable} />,
    },
  ];

  return (
    <ul className={styles.acc}>
      {rows.map((row) => {
        const expanded = open === row.id;
        return (
          <li key={row.id} className={styles.accItem} data-open={expanded || undefined}>
            <button
              type="button"
              className={styles.accHead}
              aria-expanded={expanded}
              aria-controls={`${ids}-${row.id}`}
              onClick={() => setOpen(expanded ? null : row.id)}
            >
              <strong>{row.title}</strong>
              <span className={styles.accSummary}>{row.summary}</span>
              <span className={styles.chev} aria-hidden="true">
                ›
              </span>
            </button>
            <div id={`${ids}-${row.id}`} className={styles.accBody} hidden={!expanded}>
              {row.body}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

type Set = (patch: Partial<ProxySettings>) => void;

function AccessEditor({
  value,
  set,
  groups,
  editable,
}: {
  value: ProxySettings;
  set: Set;
  groups: Group[] | null;
  editable: boolean;
}) {
  const { t } = useI18n();
  const ids = useId();
  const [restricted, setRestricted] = useState(
    value.access.networks.length > 0 || value.access.groups.length > 0,
  );
  const [typed, setTyped] = useState("");
  const access = value.access;
  const setAccess = (next: Partial<ProxySettings["access"]>) => set({ access: { ...access, ...next } });
  const addNets = (nets: string[]) =>
    setAccess({ networks: [...access.networks, ...nets.filter((n) => n && !access.networks.includes(n))] });

  return (
    <div className={styles.stack}>
      {editable ? (
        <Seg
          options={[
            { value: "all", label: t("port.px.access.all") },
            { value: "list", label: t("port.px.access.list") },
          ]}
          value={restricted ? "list" : "all"}
          onChange={(next) => {
            setRestricted(next === "list");
            if (next === "all") setAccess({ networks: [], groups: [] });
          }}
          ariaLabel={t("port.px.access")}
        />
      ) : (
        <span>{restricted ? t("port.px.access.list") : t("port.px.access.all")}</span>
      )}
      {restricted && editable && access.networks.length === 0 && access.groups.length === 0 ? (
        <p className={styles.kindHint} data-tone="warn">
          {t("port.px.access.empty")}
        </p>
      ) : null}
      {restricted ? (
        <>
          <div className={styles.field}>
            <label htmlFor={`${ids}-net`} className={styles.label}>
              {t("port.px.access.networks")}
            </label>
            <div className={styles.chips}>
              {access.networks.map((net) => (
                <span key={net} className={styles.chipItem}>
                  <span className={styles.mono}>{net}</span>
                  {editable ? (
                    <button
                      type="button"
                      className={styles.chipX}
                      aria-label={`${t("port.px.remove")} ${net}`}
                      onClick={() => setAccess({ networks: access.networks.filter((n) => n !== net) })}
                    >
                      ×
                    </button>
                  ) : null}
                </span>
              ))}
            </div>
            {editable ? (
              <div className={styles.addRow}>
                <input
                  id={`${ids}-net`}
                  className={`${styles.input} ${styles.mono}`}
                  value={typed}
                  onChange={(e) => setTyped(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      addNets([typed.trim()]);
                      setTyped("");
                    }
                  }}
                  placeholder="192.168.20.0/24"
                  autoComplete="off"
                  spellCheck={false}
                  maxLength={64}
                />
                <button
                  type="button"
                  className={styles.ghostButton}
                  onClick={() => {
                    addNets([typed.trim()]);
                    setTyped("");
                  }}
                  disabled={!typed.trim()}
                >
                  {t("port.px.add")}
                </button>
                <button type="button" className={styles.ghostButton} onClick={() => addNets(PRIVATE_NETS)}>
                  {t("port.px.access.private")}
                </button>
              </div>
            ) : null}
          </div>
          <div className={styles.field}>
            <span className={styles.label}>{t("port.px.access.groups")}</span>
            {groups && groups.length > 0 ? (
              <div className={styles.chips} role="group" aria-label={t("port.px.access.groups")}>
                {groups.map((group) => {
                  const on = access.groups.includes(group.id);
                  return (
                    <button
                      key={group.id}
                      type="button"
                      className={styles.chipToggle}
                      aria-pressed={on}
                      disabled={!editable}
                      onClick={() =>
                        setAccess({
                          groups: on ? access.groups.filter((g) => g !== group.id) : [...access.groups, group.id],
                        })
                      }
                    >
                      {group.name}
                    </button>
                  );
                })}
              </div>
            ) : (
              <span className={styles.kindHint}>{t("port.px.access.noGroups")}</span>
            )}
          </div>
          <p className={styles.kindHint}>{t("port.px.access.hint")}</p>
        </>
      ) : null}
    </div>
  );
}

function LoginEditor({ value, set, editable }: { value: ProxySettings; set: Set; editable: boolean }) {
  const { t } = useI18n();
  const ids = useId();
  const auth = value.auth;
  const setAuth = (next: Partial<ProxySettings["auth"]>) => set({ auth: { ...auth, ...next } });
  const chosen = auth.users ?? [];
  const [accounts, setAccounts] = useState<string[] | null>(null);
  const [accountsFailed, setAccountsFailed] = useState(false);
  const wantAccounts = auth.mode === "justdns";
  useEffect(() => {
    if (!wantAccounts) return;
    const ctl = new AbortController();
    api
      .users(ctl.signal)
      .then((list) => {
        setAccounts(list.map((u) => u.username));
        setAccountsFailed(false);
      })
      .catch(() => {
        if (!ctl.signal.aborted) setAccountsFailed(true);
      });
    return () => ctl.abort();
  }, [wantAccounts]);
  // Stored names no longer on the node stay visible, to untick them.
  const shown = [...(accounts ?? []), ...chosen.filter((u) => !(accounts ?? []).includes(u))].sort((a, b) =>
    a.localeCompare(b),
  );
  const toggleUser = (name: string) =>
    setAuth({ users: chosen.includes(name) ? chosen.filter((u) => u !== name) : [...chosen, name] });
  const modeLabel = {
    off: t("port.px.login.off"),
    justdns: t("port.px.login.justdns"),
    basic: t("port.px.login.basic"),
  };
  return (
    <div className={styles.stack}>
      {editable ? (
        <Seg
          options={[
            { value: "off", label: t("port.px.login.off") },
            { value: "justdns", label: t("port.px.login.justdns") },
            { value: "basic", label: t("port.px.login.basic") },
          ]}
          value={auth.mode}
          onChange={(mode: ProxyAuthMode) => setAuth({ mode, basicPassword: undefined })}
          ariaLabel={t("port.px.login")}
        />
      ) : (
        <span>{modeLabel[auth.mode]}</span>
      )}
      {auth.mode === "justdns" ? (
        <div className={styles.field}>
          <span id={`${ids}-users`} className={styles.label}>
            {t("port.px.login.users")}
          </span>
          {shown.length > 0 ? (
            <div className={styles.chips} role="group" aria-labelledby={`${ids}-users`}>
              {shown.map((name) => {
                const on = chosen.includes(name);
                const gone = accounts !== null && !accounts.includes(name);
                return (
                  <button
                    key={name}
                    type="button"
                    className={styles.chipToggle}
                    aria-pressed={on}
                    disabled={!editable}
                    title={gone ? t("port.px.login.userGone") : undefined}
                    onClick={() => toggleUser(name)}
                  >
                    {gone ? `${name} (${t("port.px.login.userGoneShort")})` : name}
                  </button>
                );
              })}
            </div>
          ) : accountsFailed ? (
            <span className={styles.kindHint}>{t("port.px.login.usersFailed")}</span>
          ) : null}
          <span className={styles.kindHint}>
            {chosen.length === 0 ? t("port.px.login.usersAll") : t("port.px.login.usersSome", { n: chosen.length })}
          </span>
          <span className={styles.kindHint}>{t("port.px.login.justdnsHint")}</span>
        </div>
      ) : auth.mode === "basic" ? (
        <>
          <div className={styles.fields}>
            <div className={styles.field}>
              <label htmlFor={`${ids}-bu`} className={styles.label}>
                {t("port.px.login.basicUser")}
              </label>
              <input
                id={`${ids}-bu`}
                className={styles.input}
                value={auth.basicUser ?? ""}
                onChange={(e) => setAuth({ basicUser: e.target.value })}
                autoComplete="off"
                spellCheck={false}
                maxLength={64}
                readOnly={!editable}
              />
            </div>
            <div className={styles.field}>
              <label htmlFor={`${ids}-bp`} className={styles.label}>
                {t("port.px.login.basicPassword")}
              </label>
              <input
                id={`${ids}-bp`}
                className={styles.input}
                type="password"
                value={auth.basicPassword ?? ""}
                onChange={(e) => setAuth({ basicPassword: e.target.value })}
                placeholder={auth.basicPasswordSet ? t("port.px.login.basicKeep") : ""}
                autoComplete="new-password"
                maxLength={256}
                readOnly={!editable}
              />
            </div>
          </div>
          <span className={styles.kindHint}>{t("port.px.login.basicHint")}</span>
        </>
      ) : null}
    </div>
  );
}

function Rules({
  rules,
  onChange,
  editable,
}: {
  rules: HeaderSetting[];
  onChange: (next: HeaderSetting[]) => void;
  editable: boolean;
}) {
  const { t } = useI18n();
  // Stable row keys: removing a row keeps focus and typed text on the others.
  const counter = useRef(0);
  const [keys, setKeys] = useState<number[]>(() => rules.map(() => counter.current++));
  const rowKeys = rules.map((_, i) => keys[i] ?? -1 - i);
  const update = (index: number, patch: Partial<HeaderSetting>) =>
    onChange(rules.map((rule, i) => (i === index ? { ...rule, ...patch } : rule)));
  const removeAt = (index: number) => {
    setKeys(rowKeys.filter((_, i) => i !== index));
    onChange(rules.filter((_, i) => i !== index));
  };
  const add = () => {
    setKeys([...rowKeys, counter.current++]);
    onChange([...rules, { name: "", value: "" }]);
  };
  return (
    <div className={styles.kv}>
      {rules.length > 0 ? (
        <div className={styles.kvHead} aria-hidden="true">
          <span>{t("port.px.rule.action")}</span>
          <span>{t("port.px.rule.name")}</span>
          <span>{t("port.px.rule.value")}</span>
          <span />
        </div>
      ) : null}
      {rules.map((rule, index) => (
        <div key={rowKeys[index]} className={styles.kvRow}>
          <select
            className={`${styles.input} ${styles.small}`}
            value={rule.remove ? "remove" : "set"}
            onChange={(e) =>
              update(
                index,
                e.target.value === "remove" ? { remove: true, value: undefined } : { remove: false, value: "" },
              )
            }
            disabled={!editable}
            aria-label={t("port.px.rule.action")}
          >
            <option value="set">{t("port.px.rule.set")}</option>
            <option value="remove">{t("port.px.rule.remove")}</option>
          </select>
          <input
            className={`${styles.input} ${styles.mono} ${styles.small}`}
            value={rule.name}
            onChange={(e) => update(index, { name: e.target.value })}
            placeholder="X-Forwarded-Prefix"
            aria-label={t("port.px.rule.name")}
            autoComplete="off"
            spellCheck={false}
            maxLength={64}
            readOnly={!editable}
          />
          <input
            className={`${styles.input} ${styles.mono} ${styles.small}`}
            value={rule.remove ? "" : (rule.value ?? "")}
            onChange={(e) => update(index, { value: e.target.value })}
            aria-label={t("port.px.rule.value")}
            autoComplete="off"
            spellCheck={false}
            maxLength={1024}
            disabled={rule.remove}
            readOnly={!editable}
          />
          {editable ? (
            <button
              type="button"
              className={styles.chipX}
              aria-label={`${t("port.px.remove")} ${rule.name}`}
              onClick={() => removeAt(index)}
            >
              ×
            </button>
          ) : (
            <span />
          )}
        </div>
      ))}
      {editable && rules.length < 20 ? (
        <button type="button" className={styles.addButton} onClick={add}>
          {t("port.px.rule.add")}
        </button>
      ) : null}
    </div>
  );
}

function ConnEditor({ value, set, editable }: { value: ProxySettings; set: Set; editable: boolean }) {
  const { t } = useI18n();
  const ids = useId();
  return (
    <div className={styles.stack}>
      <div className={styles.switchRow}>
        <span>
          <strong>{t("port.px.ws")}</strong>
          <span className={styles.rowBody}>{t("port.px.wsBody")}</span>
        </span>
        <Toggle
          checked={value.websocket}
          onChange={(websocket) => set({ websocket })}
          label={t("port.px.ws")}
          disabled={!editable}
        />
      </div>
      <div className={styles.switchRow}>
        <span>
          <strong>{t("port.px.verify")}</strong>
          <span className={styles.rowBody}>{t("port.px.verifyBody")}</span>
        </span>
        <Toggle
          checked={value.verifyTls}
          onChange={(verifyTls) => set({ verifyTls })}
          label={t("port.px.verify")}
          disabled={!editable}
        />
      </div>
      <div className={styles.limits}>
        <div className={styles.field}>
          <label htmlFor={`${ids}-rt`} className={styles.label}>
            {t("port.px.respTimeout")}
          </label>
          <NumField
            id={`${ids}-rt`}
            min={5}
            max={3600}
            value={value.responseTimeoutSecs}
            onChange={(n) => set({ responseTimeoutSecs: n })}
            editable={editable}
          />
        </div>
        <div className={styles.field}>
          <label htmlFor={`${ids}-it`} className={styles.label}>
            {t("port.px.idle")}
          </label>
          <NumField
            id={`${ids}-it`}
            min={15}
            max={86400}
            value={value.idleTimeoutSecs}
            onChange={(n) => set({ idleTimeoutSecs: n })}
            editable={editable}
          />
        </div>
        <div className={styles.field}>
          <label htmlFor={`${ids}-mb`} className={styles.label}>
            {t("port.px.maxBody")}
          </label>
          <NumField
            id={`${ids}-mb`}
            min={0}
            max={102400}
            value={value.maxBodyMb}
            onChange={(n) => set({ maxBodyMb: n })}
            editable={editable}
          />
        </div>
      </div>
    </div>
  );
}

/** Number input that keeps what is typed and clamps on leaving the field. */
function NumField({
  id,
  min,
  max,
  value,
  onChange,
  editable,
}: {
  id: string;
  min: number;
  max: number;
  value: number;
  onChange: (next: number) => void;
  editable: boolean;
}) {
  const [raw, setRaw] = useState(String(value));
  useEffect(() => {
    setRaw((now) => (Number(now) === value && now.trim() !== "" ? now : String(value)));
  }, [value]);
  const clamp = (text: string) => {
    const n = Math.floor(Number(text));
    return Number.isFinite(n) && text.trim() !== "" ? Math.min(max, Math.max(min, n)) : value;
  };
  return (
    <input
      id={id}
      className={styles.input}
      type="number"
      min={min}
      max={max}
      value={raw}
      onChange={(e) => {
        setRaw(e.target.value);
        const n = Number(e.target.value);
        if (e.target.value.trim() !== "" && Number.isInteger(n) && n >= min && n <= max) onChange(n);
      }}
      onBlur={() => {
        const n = clamp(raw);
        setRaw(String(n));
        if (n !== value) onChange(n);
      }}
      readOnly={!editable}
    />
  );
}

function RateLimitEditor({
  value,
  set,
  editable,
}: {
  value: ProxySettings;
  set: Set;
  editable: boolean;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.stack}>
      <div className={styles.field}>
        <span className={styles.label}>{t("port.px.ratelimit.perIp")}</span>
        <NumField
          id="rl-ip"
          value={value.rateLimitPerIp ?? 0}
          onChange={(rateLimitPerIp: number) => set({ rateLimitPerIp })}
          min={0}
          max={100000}
          editable={editable}
        />
        <span className={styles.kindHint}>{t("port.px.ratelimit.perIpHint")}</span>
      </div>
      <div className={styles.field}>
        <span className={styles.label}>{t("port.px.ratelimit.total")}</span>
        <NumField
          id="rl-total"
          value={value.rateLimitTotal ?? 0}
          onChange={(rateLimitTotal: number) => set({ rateLimitTotal })}
          min={0}
          max={1000000}
          editable={editable}
        />
        <span className={styles.kindHint}>{t("port.px.ratelimit.totalHint")}</span>
      </div>
    </div>
  );
}

type PathRoute = { matchType: "prefix" | "exact"; path: string; target: string };

function PathRoutesEditor({
  value,
  set,
  editable,
}: {
  value: ProxySettings;
  set: Set;
  editable: boolean;
}) {
  const { t } = useI18n();
  const routes: PathRoute[] = value.pathRoutes ?? [];
  const update = (idx: number, patch: Partial<PathRoute>) => {
    const next = routes.map((r, i) => (i === idx ? { ...r, ...patch } : r));
    set({ pathRoutes: next });
  };
  const add = () => set({ pathRoutes: [...routes, { matchType: "prefix", path: "/", target: "" }] });
  const remove = (idx: number) => set({ pathRoutes: routes.filter((_, i) => i !== idx) });

  return (
    <div className={styles.stack}>
      <p className={styles.kindHint}>{t("port.px.pathroutes.hint")}</p>
      {routes.map((route, idx) => (
        <div key={idx} className={styles.ruleRow}>
          <Seg
            options={[
              { value: "prefix", label: t("port.px.pathroutes.prefix") },
              { value: "exact", label: t("port.px.pathroutes.exact") },
            ]}
            value={route.matchType}
            onChange={(matchType) => update(idx, { matchType: matchType as "prefix" | "exact" })}
            ariaLabel={t("port.px.pathroutes.matchType")}
          />
          <input
            className={styles.ruleInput}
            value={route.path}
            onChange={(e) => update(idx, { path: e.target.value })}
            placeholder="/api"
            disabled={!editable}
          />
          <span className={styles.ruleArrow}>→</span>
          <input
            className={styles.ruleInput}
            value={route.target}
            onChange={(e) => update(idx, { target: e.target.value })}
            placeholder="http://10.0.0.5:8080"
            disabled={!editable}
          />
          {editable && (
            <button type="button" className={styles.ruleRemove} onClick={() => remove(idx)}>
              ×
            </button>
          )}
        </div>
      ))}
      {editable && (
        <button type="button" className={styles.addRule} onClick={add}>
          + {t("port.px.pathroutes.add")}
        </button>
      )}
    </div>
  );
}

function RedirectsEditor({
  value,
  set,
  editable,
}: {
  value: ProxySettings;
  set: Set;
  editable: boolean;
}) {
  const { t } = useI18n();
  const domains: string[] = value.redirectDomains ?? [];
  const updateDomain = (idx: number, v: string) => {
    const next = domains.map((d, i) => (i === idx ? v : d));
    set({ redirectDomains: next });
  };
  const addDomain = () => set({ redirectDomains: [...domains, ""] });
  const removeDomain = (idx: number) => set({ redirectDomains: domains.filter((_, i) => i !== idx) });

  return (
    <div className={styles.stack}>
      <div className={styles.field}>
        <Toggle
          checked={value.forceHttps ?? false}
          onChange={(forceHttps) => set({ forceHttps })}
          disabled={!editable}
          label={t("port.px.redirects.forceHttps")}
        />
        <span className={styles.kindHint}>{t("port.px.redirects.forceHttpsHint")}</span>
      </div>
      <div className={styles.field}>
        <span className={styles.label}>{t("port.px.redirects.domainLabel")}</span>
        <span className={styles.kindHint}>{t("port.px.redirects.domainHint")}</span>
      </div>
      {domains.map((domain, idx) => (
        <div key={idx} className={styles.ruleRow}>
          <input
            className={styles.ruleInput}
            value={domain}
            onChange={(e) => updateDomain(idx, e.target.value)}
            placeholder="alte-domain.de"
            disabled={!editable}
          />
          <span className={styles.ruleArrow}>→ 301</span>
          {editable && (
            <button type="button" className={styles.ruleRemove} onClick={() => removeDomain(idx)}>
              ×
            </button>
          )}
        </div>
      ))}
      {editable && (
        <button type="button" className={styles.addRule} onClick={addDomain}>
          + {t("port.px.redirects.addDomain")}
        </button>
      )}
    </div>
  );
}

function CacheEditor({
  value,
  set,
  editable,
}: {
  value: ProxySettings;
  set: (patch: Partial<ProxySettings>) => void;
  editable: boolean;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.section}>
      <div className={styles.field}>
        <Toggle
          checked={value.cacheEnabled ?? false}
          onChange={(cacheEnabled) => set({ cacheEnabled })}
          disabled={!editable}
          label={t("port.px.cache.enabled")}
        />
        <span className={styles.kindHint}>{t("port.px.cache.enabledHint")}</span>
      </div>
      {value.cacheEnabled && (
        <>
          <div className={styles.field}>
            <span className={styles.label}>{t("port.px.cache.maxTtl")}</span>
            <input
              type="number"
              min={0}
              className={styles.numInput}
              value={value.cacheMaxTtlSecs ?? 0}
              onChange={(e) => set({ cacheMaxTtlSecs: Math.max(0, Number(e.target.value) || 0) })}
              disabled={!editable}
            />
            <span className={styles.kindHint}>{t("port.px.cache.maxTtlHint")}</span>
          </div>
          <div className={styles.field}>
            <span className={styles.label}>{t("port.px.cache.maxBody")}</span>
            <input
              type="number"
              min={0}
              className={styles.numInput}
              value={value.cacheMaxBodyKb ?? 0}
              onChange={(e) => set({ cacheMaxBodyKb: Math.max(0, Number(e.target.value) || 0) })}
              disabled={!editable}
            />
            <span className={styles.kindHint}>{t("port.px.cache.maxBodyHint")}</span>
          </div>
        </>
      )}
    </div>
  );
}
