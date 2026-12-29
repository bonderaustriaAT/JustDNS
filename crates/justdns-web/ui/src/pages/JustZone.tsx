import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { NavLink } from "react-router-dom";

import {
  CertBadge,
  CertPicker,
  dropCreatedOrder,
  linkToChoice,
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
  type CertOptions,
  type Zone,
  type ZoneRecord,
  type ZoneTestView,
  type ZoneView,
} from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { useSettings } from "../state/settings";
import rw from "./Rewrites.module.css";
import styles from "./JustZone.module.css";

const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

function splitTokens(raw: string): string[] {
  return raw
    .split(/[\s,]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}

function isIp(token: string): boolean {
  return IPV4.test(token) || token.includes(":");
}

/** Full name of `label` in `zone`, as the server stores it. */
function fullName(zone: string, label: string): string {
  const clean = label.trim().toLowerCase().replace(/\.$/, "");
  if (clean === "" || clean === "@" || clean === zone) return zone;
  if (clean.endsWith(`.${zone}`)) return clean;
  return `${clean}.${zone}`;
}

/** Longest zone that holds `name`. */
function ownerZone(name: string, zones: Zone[]): string | undefined {
  return zones
    .filter((z) => name === z.name || name.endsWith(`.${z.name}`))
    .reduce<string | undefined>((best, z) => (best && best.length >= z.name.length ? best : z.name), undefined);
}

/** A/AAAA tag for an address entry. */
function addressTag(record: ZoneRecord): string {
  const v4 = record.aliases.length > 0 || record.ips.some((ip) => !ip.includes(":"));
  const v6 = record.ips.some((ip) => ip.includes(":"));
  if (v4 && v6) return "A · AAAA";
  return v6 ? "AAAA" : "A";
}

const ICON = {
  arrow: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 12h15m-5-5 5 5-5 5" />
    </svg>
  ),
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
  object: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <rect x="4" y="4" width="16" height="16" rx="4" />
      <path d="M9 12h6M12 9v6" />
    </svg>
  ),
  chevron: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="m9 6 6 6-6 6" />
    </svg>
  ),
  warn: (
    <svg className={rw.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 4 3 20h18L12 4z" />
      <path d="M12 10v5M12 17.5v.01" />
    </svg>
  ),
};

type Confirm = { kind: "zone"; zone: string } | { kind: "record"; zone: string; label: string };

export function JustZone() {
  const { t } = useI18n();
  const { isAdmin, isPrimary } = useAuth();
  const canWrite = isAdmin && isPrimary;
  const { settings, loaded } = useSettings();
  const moduleOn = settings.modules?.justZone?.enabled ?? false;

  const [view, setView] = useState<ZoneView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [editing, setEditing] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [newZone, setNewZone] = useState<string | null>(null);
  const [testName, setTestName] = useState("");
  const [test, setTest] = useState<ZoneTestView | null>(null);
  const { options: certOptions, reload: reloadCerts } = useCertOptions();

  const load = useCallback(
    (signal?: AbortSignal) =>
      api
        .justZone(signal)
        .then((next) => {
          setView(next);
          return next;
        })
        .catch(() => {
          if (!signal?.aborted) setError(t("zone.loadFailed"));
          return null;
        }),
    [t],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal).then((next) => {
      if (next && next.zones.length > 0) setOpen(new Set([next.zones[0].name]));
    });
    return () => controller.abort();
  }, [load]);

  const zones = useMemo(() => view?.zones ?? [], [view]);
  const total = zones.reduce((n, z) => n + z.records.length, 0);
  const activeZones = zones.filter((z) => z.enabled).length;

  /** Run a write, show the server's message on failure. */
  async function run(action: () => Promise<unknown>): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      await action();
      await load();
      return true;
    } catch (err) {
      setError(apiErrorText(err) ?? t("common.saveFailed"));
      return false;
    } finally {
      setBusy(false);
    }
  }

  /** Lock the page while `action` runs (certificate request before a save). */
  async function hold<T>(action: () => Promise<T>): Promise<T> {
    setBusy(true);
    try {
      return await action();
    } finally {
      setBusy(false);
    }
  }

  const saveZone = (old: string, zone: Zone) => run(() => api.updateZone(old, zone));

  async function createZone(event: FormEvent) {
    event.preventDefault();
    const name = (newZone ?? "").trim().toLowerCase().replace(/\.$/, "");
    if (!name || !view) return;
    const zone: Zone = {
      name,
      enabled: true,
      defaultTtl: view.defaultTtl,
      unknown: "forward",
      note: "",
      records: [],
    };
    if (await run(() => api.createZone(zone))) {
      setNewZone(null);
      setOpen((prev) => new Set(prev).add(name));
    }
  }

  async function runTest(event: FormEvent) {
    event.preventDefault();
    const name = testName.trim();
    if (!name) return;
    setError(null);
    try {
      setTest(await api.testZoneName(name));
    } catch (err) {
      setTest(null);
      setError(apiErrorText(err) ?? t("zone.testFailed"));
    }
  }

  async function confirmDelete() {
    if (!confirm) return;
    if (confirm.kind === "zone") {
      await run(() => api.deleteZone(confirm.zone));
    } else {
      const zone = zones.find((z) => z.name === confirm.zone);
      if (zone) {
        await saveZone(zone.name, {
          ...zone,
          records: zone.records.filter((r) => r.label !== confirm.label),
        });
      }
    }
    setConfirm(null);
  }

  return (
    <div className={rw.page}>
      <header className={rw.head}>
        <div className={rw.headText}>
          <h1 className={rw.title}>
            {t("zone.title")}
            <InfoHint label={t("zone.title")} text={t("zone.hint")} />
          </h1>
          <p className={rw.say}>
            {zones.length > 0
              ? rich(t("zone.sentence", { zones: "§0§", on: "§1§", records: "§2§" }), [
                  zones.length,
                  activeZones,
                  total,
                ])
              : t("zone.lead")}
          </p>
        </div>
      </header>

      {loaded && !moduleOn ? (
        <div className={styles.notice} role="status">
          <p>{t("zone.moduleOff")}</p>
          <NavLink to="/module" className={styles.noticeLink}>
            {t("zone.moduleOffLink")}
          </NavLink>
        </div>
      ) : null}

      {error ? (
        <p className={rw.banner} role="alert">
          {error}
        </p>
      ) : null}

      <section className={rw.card} aria-label={t("zone.testTitle")}>
        <form className={`${rw.composer} ${styles.tester}`} data-quiet onSubmit={runTest}>
          <div className={styles.testerRow}>
            <input
              className={`${rw.inp} ${rw.mono}`}
              value={testName}
              onChange={(event) => setTestName(event.target.value)}
              placeholder={t("zone.testPlaceholder")}
              aria-label={t("zone.testTitle")}
              autoComplete="off"
              spellCheck={false}
            />
            <button type="submit" className={rw.btnGhost} disabled={!testName.trim()}>
              {t("zone.testButton")}
            </button>
            {canWrite ? (
              <button
                type="button"
                className={rw.btn}
                disabled={busy || (view !== null && zones.length >= view.maxZones)}
                onClick={() => setNewZone((current) => (current === null ? "" : null))}
              >
                {t("zone.create")}
              </button>
            ) : null}
          </div>
          {test ? <TestResult test={test} /> : null}
        </form>
        {newZone !== null ? (
          <form className={`${rw.composer} ${styles.newZone}`} onSubmit={createZone}>
            <div className={styles.testerRow}>
              <input
                className={`${rw.inp} ${rw.mono}`}
                value={newZone}
                onChange={(event) => setNewZone(event.target.value)}
                placeholder={t("zone.namePlaceholder")}
                aria-label={t("zone.nameAria")}
                autoComplete="off"
                spellCheck={false}
                autoFocus
              />
              <button type="button" className={rw.btnGhost} onClick={() => setNewZone(null)}>
                {t("zone.cancel")}
              </button>
              <button type="submit" className={rw.btn} disabled={busy || !newZone.trim()}>
                {t("zone.createSave")}
              </button>
            </div>
            <p className={rw.hint}>{t("zone.createHint")}</p>
          </form>
        ) : null}
      </section>

      {view && zones.length === 0 ? (
        <section className={rw.card}>
          <div className={rw.empty}>
            <h3>{t("zone.emptyTitle")}</h3>
            <p>{t("zone.empty")}</p>
          </div>
        </section>
      ) : null}

      {zones.map((zone) => (
        <ZoneCard
          key={zone.name}
          zone={zone}
          zones={zones}
          view={view as ZoneView}
          open={open.has(zone.name)}
          certOptions={certOptions}
          onCertsChanged={reloadCerts}
          hold={hold}
          busy={busy}
          canWrite={canWrite}
          editing={editing}
          onOpen={(next) =>
            setOpen((prev) => {
              const out = new Set(prev);
              if (next) out.add(zone.name);
              else out.delete(zone.name);
              return out;
            })
          }
          onEdit={setEditing}
          onSave={(next) => saveZone(zone.name, next)}
          onDeleteZone={() => setConfirm({ kind: "zone", zone: zone.name })}
          onDeleteRecord={(label) => setConfirm({ kind: "record", zone: zone.name, label })}
        />
      ))}

      {confirm ? (
        <ConfirmDialog
          title={t(confirm.kind === "zone" ? "zone.deleteZoneTitle" : "zone.deleteRecordTitle")}
          body={
            confirm.kind === "zone"
              ? t("zone.deleteZoneBody", { name: confirm.zone })
              : t("zone.deleteRecordBody", { name: fullName(confirm.zone, confirm.label) })
          }
          confirmLabel={t("zone.delete")}
          cancelLabel={t("zone.cancel")}
          busy={busy}
          onConfirm={() => void confirmDelete()}
          onCancel={() => setConfirm(null)}
        />
      ) : null}
    </div>
  );
}

/** Who answers the tested name. */
function TestResult({ test }: { test: ZoneTestView }) {
  const { t } = useI18n();
  const answer = test.answer.join(", ");
  let text: string;
  switch (test.verdict) {
    case "rewrite":
      text = t("zone.testRewrite", { answer });
      break;
    case "zone":
      text =
        test.kind === "cname"
          ? t("zone.testCname", { entry: test.entry ?? "", zone: test.zone ?? "", answer })
          : t("zone.testAddress", {
              entry: test.entry ?? "",
              zone: test.zone ?? "",
              answer: answer || t("zone.noAddress"),
            });
      break;
    case "pass":
      text = t("zone.testPass", { entry: test.entry ?? "", zone: test.zone ?? "" });
      break;
    case "nodata":
      text = t("zone.testNoData", { zone: test.zone ?? "" });
      break;
    case "nxdomain":
      text = t("zone.testNx", { zone: test.zone ?? "" });
      break;
    case "off":
      text = t("zone.testOff");
      break;
    default:
      text = t("zone.testForward");
  }
  return (
    <p className={styles.testResult} data-verdict={test.verdict} role="status">
      <span className={styles.testName}>{test.name}</span>
      <span>{text}</span>
      {test.ttl !== undefined ? <span className={styles.ttl}>TTL {test.ttl} s</span> : null}
    </p>
  );
}

function ZoneCard({
  zone,
  zones,
  view,
  certOptions,
  onCertsChanged,
  hold,
  open,
  busy,
  canWrite,
  editing,
  onOpen,
  onEdit,
  onSave,
  onDeleteZone,
  onDeleteRecord,
}: {
  zone: Zone;
  zones: Zone[];
  view: ZoneView;
  certOptions: CertOptions | null;
  onCertsChanged: () => void;
  hold: <T>(action: () => Promise<T>) => Promise<T>;
  open: boolean;
  busy: boolean;
  canWrite: boolean;
  editing: string | null;
  onOpen: (open: boolean) => void;
  onEdit: (key: string | null) => void;
  onSave: (zone: Zone) => Promise<boolean>;
  onDeleteZone: () => void;
  onDeleteRecord: (label: string) => void;
}) {
  const { t } = useI18n();
  const [ttl, setTtl] = useState(String(zone.defaultTtl));
  useEffect(() => setTtl(String(zone.defaultTtl)), [zone.defaultTtl]);

  const shadowed = view.shadowed.filter((name) => ownerZone(name, zones) === zone.name);
  const locked = busy || !canWrite;
  const count = zone.records.length;

  async function commitTtl() {
    const value = Number(ttl);
    if (locked || ttl.trim() === "" || !Number.isInteger(value) || value < 0 || value > view.maxTtl) {
      setTtl(String(zone.defaultTtl));
      return;
    }
    if (value !== zone.defaultTtl && !(await onSave({ ...zone, defaultTtl: value }))) {
      setTtl(String(zone.defaultTtl));
    }
  }

  function saveRecord(oldLabel: string | null, record: ZoneRecord) {
    const records =
      oldLabel === null
        ? [...zone.records, record]
        : zone.records.map((r) => (r.label === oldLabel ? record : r));
    return onSave({ ...zone, records });
  }

  return (
    <section className={`${rw.card} ${styles.zone}`} data-open={open || undefined} data-off={!zone.enabled || undefined}>
      <div className={styles.bar}>
        <button
          type="button"
          className={`${rw.iconBtn} ${styles.chevron}`}
          aria-expanded={open}
          aria-label={t(open ? "zone.collapse" : "zone.expand", { name: zone.name })}
          onClick={() => onOpen(!open)}
        >
          {ICON.chevron}
        </button>
        <h2 className={styles.zoneName}>{zone.name}</h2>
        {open ? (
          <>
            <label className={styles.lab} htmlFor={`ttl-${zone.name}`}>
              {t("zone.defaultTtl")}
            </label>
            <input
              id={`ttl-${zone.name}`}
              className={`${rw.inp} ${rw.mono} ${styles.ttlInput}`}
              value={ttl}
              inputMode="numeric"
              disabled={locked}
              onChange={(event) => setTtl(event.target.value.replace(/[^\d]/g, ""))}
              onBlur={() => void commitTtl()}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void commitTtl();
                }
              }}
            />
            <Seg
              ariaLabel={t("zone.unknownAria")}
              value={zone.unknown}
              disabled={locked}
              options={[
                { value: "forward", label: t("zone.unknownForward") },
                { value: "nxdomain", label: t("zone.unknownNx") },
              ]}
              onChange={(unknown) => {
                if (!locked && unknown !== zone.unknown) void onSave({ ...zone, unknown });
              }}
            />
            <button
              type="button"
              className={rw.iconBtn}
              data-danger
              aria-label={t("zone.deleteZoneAria", { name: zone.name })}
              title={t("zone.deleteZoneTitle")}
              disabled={locked}
              onClick={onDeleteZone}
            >
              {ICON.trash}
            </button>
          </>
        ) : (
          <span className={styles.meta}>
            <span className={styles.lab}>{t(count === 1 ? "zone.countOne" : "zone.count", { n: count })}</span>
            {zone.enabled ? (
              <>
                <span className={styles.tag}>TTL {zone.defaultTtl} s</span>
                {zone.unknown === "nxdomain" ? <span className={styles.tag}>{t("zone.unknownNx")}</span> : null}
              </>
            ) : (
              <span className={styles.tag}>{t("zone.off")}</span>
            )}
          </span>
        )}
        <Toggle
          label={t(zone.enabled ? "zone.zoneDisableAria" : "zone.zoneEnableAria", { name: zone.name })}
          checked={zone.enabled}
          disabled={locked}
          onChange={(enabled) => void onSave({ ...zone, enabled })}
        />
      </div>

      {open ? (
        <>
          {count > 0 ? (
            <>
              <div className={`${rw.thead} ${styles.row}`} aria-hidden="true">
                <span />
                <span>{t("zone.colName")}</span>
                <span />
                <span>{t("zone.colAnswer")}</span>
                <span>TTL</span>
                <span>{t("zone.colLastSeen")}</span>
                <span />
              </div>
              <ul className={rw.rows}>
                {zone.records.map((record) => {
                  const key = `${zone.name}/${record.label}`;
                  return (
                    <RecordRow
                      key={key}
                      zone={zone}
                      record={record}
                      certOptions={certOptions}
                      onCertsChanged={onCertsChanged}
                      hold={hold}
                      aliases={view.aliases}
                      unfiltered={view.unfiltered.includes(fullName(zone.name, record.label))}
                      editing={editing === key}
                      busy={locked}
                      onEdit={() => onEdit(key)}
                      onCancel={() => onEdit(null)}
                      onSave={async (next) => {
                        const saved = await saveRecord(record.label, next);
                        if (saved) onEdit(null);
                        return saved;
                      }}
                      onToggle={(enabled) => void saveRecord(record.label, { ...record, enabled })}
                      onDelete={() => onDeleteRecord(record.label)}
                    />
                  );
                })}
              </ul>
            </>
          ) : null}
          {shadowed.map((name) => (
            <div key={name} className={styles.note}>
              {ICON.warn}
              <span>{rich(t("zone.shadowed", { name: "§0§" }), [name])}</span>
            </div>
          ))}
          {canWrite ? (
            <RecordComposer
              zone={zone}
              aliases={view.aliases}
              certOptions={certOptions}
              onCertsChanged={onCertsChanged}
              hold={hold}
              busy={busy}
              onSave={(record) => saveRecord(null, record)}
            />
          ) : null}
        </>
      ) : null}
    </section>
  );
}

function RecordRow({
  zone,
  record,
  aliases,
  certOptions,
  onCertsChanged,
  hold,
  unfiltered,
  editing,
  busy,
  onEdit,
  onCancel,
  onSave,
  onToggle,
  onDelete,
}: {
  zone: Zone;
  record: ZoneRecord;
  aliases: string[];
  certOptions: CertOptions | null;
  onCertsChanged: () => void;
  hold: <T>(action: () => Promise<T>) => Promise<T>;
  unfiltered: boolean;
  editing: boolean;
  busy: boolean;
  onEdit: () => void;
  onCancel: () => void;
  onSave: (record: ZoneRecord) => Promise<boolean>;
  onToggle: (enabled: boolean) => void;
  onDelete: () => void;
}) {
  const { t } = useI18n();
  const name = fullName(zone.name, record.label);
  return (
    <li
      className={`${rw.row} ${editing ? "" : styles.row}`}
      data-editing={editing || undefined}
      data-off={!record.enabled || undefined}
    >
      <div className={rw.rowSwitch}>
        <Toggle
          label={t(record.enabled ? "zone.disableAria" : "zone.enableAria", { name })}
          checked={record.enabled}
          disabled={busy || editing}
          onChange={onToggle}
        />
      </div>
      {editing ? (
        <RecordComposer
          zone={zone}
          aliases={aliases}
          certOptions={certOptions}
          onCertsChanged={onCertsChanged}
          hold={hold}
          busy={busy}
          initial={record}
          onSave={onSave}
          onCancel={onCancel}
        />
      ) : (
        <>
          <span className={rw.name} title={record.note || name}>
            {name}
          </span>
          <span className={rw.arrow} aria-hidden="true">
            {ICON.arrow}
          </span>
          <span className={rw.targets}>
            <span className={styles.tag} data-k={record.kind}>
              {record.kind === "cname"
                ? "CNAME"
                : record.kind === "forward"
                  ? t("zone.passTag")
                  : addressTag(record)}
            </span>
            {record.kind === "forward" ? (
              <span className={rw.hint}>{t("zone.passRow")}</span>
            ) : record.kind === "cname" ? (
              <>
                <span className={rw.ip}>{record.target}</span>
                {unfiltered ? (
                  <span className={styles.tag} data-k="warn" title={t("zone.unfilteredTitle")}>
                    {t("zone.unfiltered")}
                  </span>
                ) : null}
              </>
            ) : (
              <>
                {record.ips.map((ip) => (
                  <span key={ip} className={rw.ip}>
                    {ip}
                  </span>
                ))}
                {record.aliases.map((alias) => (
                  <span key={alias} className={rw.objRef}>
                    {ICON.object}
                    {alias}
                  </span>
                ))}
              </>
            )}
            {record.kind === "forward" ? null : (
              <CertBadge link={record} options={certOptions} names={[name]} />
            )}
          </span>
          <span className={styles.ttl} data-default={record.ttl === null || undefined}>
            {record.kind === "forward" ? "" : `${record.ttl ?? zone.defaultTtl} s`}
          </span>
          <span className={styles.lastSeen}>
            {record.lastSeen
              ? new Date(record.lastSeen).toLocaleDateString(undefined, {
                  day: "2-digit",
                  month: "2-digit",
                  year: "numeric",
                  hour: "2-digit",
                  minute: "2-digit",
                })
              : t("zone.never")}
          </span>
          <span className={rw.rowActions}>
            <button
              type="button"
              className={rw.iconBtn}
              aria-label={t("zone.editAria", { name })}
              title={t("zone.edit")}
              disabled={busy}
              onClick={onEdit}
            >
              {ICON.edit}
            </button>
            <button
              type="button"
              className={rw.iconBtn}
              data-danger
              aria-label={t("zone.deleteRecordAria", { name })}
              title={t("zone.deleteRecordTitle")}
              disabled={busy}
              onClick={onDelete}
            >
              {ICON.trash}
            </button>
          </span>
        </>
      )}
    </li>
  );
}

/** New entry (no `initial`) or inline edit of one. */
function RecordComposer({
  zone,
  aliases,
  certOptions,
  onCertsChanged,
  hold,
  busy,
  initial,
  onSave,
  onCancel,
}: {
  certOptions: CertOptions | null;
  onCertsChanged: () => void;
  hold: <T>(action: () => Promise<T>) => Promise<T>;
  zone: Zone;
  aliases: string[];
  busy: boolean;
  initial?: ZoneRecord;
  onSave: (record: ZoneRecord) => Promise<boolean>;
  onCancel?: () => void;
}) {
  const { t } = useI18n();
  const [label, setLabel] = useState(initial?.label ?? "");
  const [value, setValue] = useState(
    initial ? (initial.kind === "cname" ? initial.target : initial.ips.join(", ")) : "",
  );
  const [pass, setPass] = useState(initial?.kind === "forward");
  const [ttl, setTtl] = useState(initial?.ttl == null ? "" : String(initial.ttl));
  const [picked, setPicked] = useState<Set<string>>(new Set(initial?.aliases ?? []));
  const [certChoice, setCertChoice] = useState<CertChoice>(linkToChoice(initial));
  const submitting = useRef(false);
  const [certProvider, setCertProvider] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const labelRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (initial) labelRef.current?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  function toggle(name: string) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    const tokens = splitTokens(value);
    const objects = [...picked];
    let record: ZoneRecord;
    const base = {
      label: label.trim() || "@",
      ttl: ttl.trim() === "" ? null : Number(ttl),
      enabled: initial?.enabled ?? true,
      note: initial?.note ?? "",
    };
    if (pass) {
      record = { ...base, ttl: null, kind: "forward", ips: [], aliases: [], target: "" };
    } else if (tokens.length > 0 && tokens.every(isIp)) {
      record = { ...base, kind: "address", ips: tokens, aliases: objects, target: "" };
    } else if (tokens.length === 0 && objects.length > 0) {
      record = { ...base, kind: "address", ips: [], aliases: objects, target: "" };
    } else if (tokens.length === 1 && objects.length === 0) {
      record = { ...base, kind: "cname", ips: [], aliases: [], target: tokens[0] };
    } else {
      setProblem(t("zone.badValue"));
      return;
    }
    setProblem(null);
    let saved = false;
    if (submitting.current) return;
    submitting.current = true;
    try {
      let resolved: Awaited<ReturnType<typeof resolveCertChoice>>;
      try {
        // Page locked meanwhile, no other zone edit can slip in.
        resolved = await hold(() =>
          resolveCertChoice(
            pass ? "" : certChoice,
            [fullName(zone.name, record.label)],
            certProvider || (certOptions?.providers[0]?.id ?? ""),
          ),
        );
      } catch (err) {
        setProblem(t("certLink.requestFailed", { error: requestError(err) }));
        return;
      }
      saved = await onSave({
        ...record,
        certId: resolved.link.certId,
        acmeOrderId: resolved.link.acmeOrderId,
      });
      if (!saved) await dropCreatedOrder(resolved.createdOrder);
      if (certChoice === "new" && !pass) onCertsChanged();
    } finally {
      submitting.current = false;
    }
    if (saved && !initial) {
      setLabel("");
      setValue("");
      setTtl("");
      setPicked(new Set());
      setCertChoice("");
      setPass(false);
    }
  }

  const preview = fullName(zone.name, label);
  const cnameLike =
    !pass && splitTokens(value).length === 1 && !isIp(splitTokens(value)[0]) && picked.size === 0;

  return (
    <form
      className={initial ? rw.rowEdit : `${rw.composer} ${styles.composer}`}
      data-quiet={initial ? undefined : true}
      onSubmit={submit}
    >
      <div className={styles.composerRow}>
        <input
          ref={labelRef}
          className={`${rw.inp} ${rw.mono}`}
          value={label}
          onChange={(event) => setLabel(event.target.value)}
          placeholder={t("zone.labelPlaceholder")}
          aria-label={t("zone.labelAria")}
          autoComplete="off"
          spellCheck={false}
        />
        <span className={rw.arrow} aria-hidden="true">
          {ICON.arrow}
        </span>
        <input
          className={`${rw.inp} ${rw.mono}`}
          value={pass ? "" : value}
          onChange={(event) => setValue(event.target.value)}
          placeholder={pass ? t("zone.passPlaceholder") : t("zone.valuePlaceholder")}
          aria-label={t("zone.valueAria")}
          autoComplete="off"
          spellCheck={false}
          disabled={pass}
        />
        <input
          className={`${rw.inp} ${rw.mono}`}
          disabled={pass}
          value={pass ? "" : ttl}
          inputMode="numeric"
          onChange={(event) => setTtl(event.target.value.replace(/[^\d]/g, ""))}
          placeholder={t("zone.ttlPlaceholder", { n: zone.defaultTtl })}
          aria-label={t("zone.ttlAria")}
        />
        {onCancel ? (
          <button type="button" className={rw.btnGhost} data-size="sm" onClick={onCancel} disabled={busy}>
            {t("zone.cancel")}
          </button>
        ) : null}
        <button type="submit" className={rw.btn} data-size={initial ? "sm" : undefined} disabled={busy}>
          {t("zone.save")}
        </button>
      </div>
      <div className={rw.aliasPick}>
        <span className={rw.aliasPickLabel}>{t("zone.mode")}</span>
        <button
          type="button"
          className={rw.chip}
          aria-pressed={pass}
          disabled={busy}
          onClick={() => setPass((on) => !on)}
          title={t("zone.passTitle")}
        >
          {t("zone.passChip")}
        </button>
      </div>
      {pass ? null : (
        <>
          <div className={rw.aliasPick}>
            <span className={rw.aliasPickLabel}>{t("zone.objects")}</span>
            {aliases.length === 0 ? (
              <span className={rw.aliasPickEmpty}>{t("zone.objectsNone")}</span>
            ) : (
              aliases.map((name) => (
                <button
                  key={name}
                  type="button"
                  className={rw.chip}
                  aria-pressed={picked.has(name)}
                  disabled={busy}
                  onClick={() => toggle(name)}
                >
                  {ICON.object}
                  {name}
                </button>
              ))
            )}
          </div>
          <CertPicker
            options={certOptions}
            names={[preview]}
            value={certChoice}
            onChange={setCertChoice}
            providerId={certProvider || (certOptions?.providers[0]?.id ?? "")}
            onProvider={setCertProvider}
            busy={busy}
            showUnavailable={!initial}
          />
        </>
      )}
      <p className={rw.hint}>
        {rich(t("zone.composerHint", { name: "§0§" }), [preview])}
        {cnameLike ? ` ${t("zone.cnameHint")}` : ""}
        {pass ? ` ${t("zone.passHint")}` : ""}
      </p>
      {problem ? (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      ) : null}
    </form>
  );
}
