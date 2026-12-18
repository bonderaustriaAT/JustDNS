import { useCallback, useEffect, useMemo, useState } from "react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import { ICONS } from "../lib/icons";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useSettings } from "../state/settings";
import styles from "./JustDhcp.module.css";

// ── Types (new multi-pool API) ──────────────────────────────────────

interface DhcpPool {
  id: string;
  name: string;
  enabled: boolean;
  range_start: string;
  range_end: string;
  exclude_ranges: { start: string; end: string }[];
  subnet_mask: string;
  gateway: string | null;
  dns_servers: string[];
  domain: string | null;
  lease_duration_secs: number;
  next_server: string | null;
  boot_filename: string | null;
  ntp_servers: string[];
  custom_options: { code: number; value: string }[];
  vendor_class_match: string | null;
}

interface Lease {
  mac: string;
  ip: string;
  hostname: string | null;
  granted_at: number;
  expires_at: number;
  remaining_secs: number;
  is_static: boolean;
  pool_id: string;
}

interface DhcpEvent {
  timestamp: number;
  event_type: "discover" | "offer" | "request" | "ack" | "nak" | "release" | "decline" | "expire" | "conflict";
  mac: string;
  ip: string;
  hostname: string | null;
  pool_id: string;
  details: string | null;
}

interface PoolStat {
  pool_id: string;
  pool_name: string;
  total: number;
  used: number;
  available: number;
}

interface DhcpView {
  enabled: boolean;
  interface: string;
  conflict_detection: boolean;
  dns_registration: boolean;
  pools: DhcpPool[];
  static_leases: { mac: string; ip: string; hostname: string | null; pool_id: string | null }[];
  leases: Lease[];
  events: DhcpEvent[];
  pool_stats: PoolStat[];
}

// ── Helpers ─────────────────────────────────────────────────────────

const IP_RE = /^(\d{1,3}\.){3}\d{1,3}$/;
function validIp(v: string): boolean { return IP_RE.test(v) && v.split(".").every(o => +o <= 255); }

function formatTs(unix: number, locale: string): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "medium" }).format(unix * 1000);
}

function formatDuration(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function leaseExpiry(l: Lease): number {
  return l.expires_at;
}

function leaseRemainingPct(l: Lease): number {
  const total = l.expires_at - l.granted_at;
  if (total <= 0) return 0;
  const now = Date.now() / 1000;
  const remaining = l.expires_at - now;
  if (remaining <= 0) return 0;
  return remaining / total;
}

const LEASE_HOURS = [1, 2, 4, 8, 12, 24, 48, 168];
function leaseDurLabel(h: number, t: (k: MessageKey, vars?: Record<string, string | number>) => string): string {
  if (h < 24) return `${h} ${t("dhcp.hours")}`;
  if (h === 24) return `1 ${t("dhcp.day")}`;
  if (h === 48) return `2 ${t("dhcp.days")}`;
  return `7 ${t("dhcp.days")}`;
}

function emptyPool(): Omit<DhcpPool, "id"> {
  return {
    name: "",
    enabled: true,
    range_start: "",
    range_end: "",
    exclude_ranges: [],
    subnet_mask: "255.255.255.0",
    gateway: null,
    dns_servers: [],
    domain: null,
    lease_duration_secs: 86400,
    next_server: null,
    boot_filename: null,
    ntp_servers: [],
    custom_options: [],
    vendor_class_match: null,
  };
}

// ── Fetcher wrappers (new endpoints) ────────────────────────────────

async function fetchDhcp(signal?: AbortSignal): Promise<DhcpView> {
  const r = await fetch("/api/dhcp", { signal });
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

async function putConfig(body: Partial<Pick<DhcpView, "enabled" | "interface" | "conflict_detection" | "dns_registration">>): Promise<void> {
  const r = await fetch("/api/dhcp/config", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(await r.text());
}

async function createPool(pool: Omit<DhcpPool, "id">): Promise<DhcpPool> {
  const r = await fetch("/api/dhcp/pools", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(pool),
  });
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

async function updatePool(id: string, fields: Partial<DhcpPool>): Promise<void> {
  const r = await fetch(`/api/dhcp/pools/${encodeURIComponent(id)}`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(fields),
  });
  if (!r.ok) throw new Error(await r.text());
}

async function deletePool(id: string): Promise<void> {
  const r = await fetch(`/api/dhcp/pools/${encodeURIComponent(id)}`, { method: "DELETE" });
  if (!r.ok) throw new Error(await r.text());
}

async function deleteLease(mac: string): Promise<void> {
  const r = await fetch(`/api/dhcp/leases/${encodeURIComponent(mac)}`, { method: "DELETE" });
  if (!r.ok) throw new Error(await r.text());
}

async function makeStatic(mac: string): Promise<void> {
  const r = await fetch(`/api/dhcp/leases/${encodeURIComponent(mac)}/static`, { method: "POST" });
  if (!r.ok) throw new Error(await r.text());
}

async function fetchEvents(limit: number, offset: number, poolId?: string): Promise<DhcpEvent[]> {
  const p = new URLSearchParams({ limit: String(limit), offset: String(offset) });
  if (poolId) p.set("pool", poolId);
  const r = await fetch(`/api/dhcp/events?${p}`);
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}


// ── Sub-components ──────────────────────────────────────────────────

const ChevronIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="9 18 15 12 9 6" />
  </svg>
);

const PlusIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round">
    <line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" />
  </svg>
);

const TrashIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="3 6 5 6 21 6" /><path d="M19 6l-1 14H6L5 6" /><path d="M10 11v6M14 11v6" />
  </svg>
);

const NetworkIcon = () => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <rect x="1" y="1" width="22" height="22" rx="4" opacity="0" />
    <circle cx="12" cy="6" r="2" /><circle cx="6" cy="18" r="2" /><circle cx="18" cy="18" r="2" />
    <path d="M12 8v4M8 16l3-4M16 16l-3-4" />
  </svg>
);

// ── Pool Editor ─────────────────────────────────────────────────────

interface PoolEditorProps {
  pool: DhcpPool;
  stat: PoolStat | undefined;
  isOpen: boolean;
  onToggle: () => void;
  onSave: (fields: Partial<DhcpPool>) => Promise<void>;
  onDelete: () => void;
  t: (k: MessageKey, vars?: Record<string, string | number>) => string;
}

function PoolEditor({ pool, stat, isOpen, onToggle, onSave, onDelete, t }: PoolEditorProps) {
  const [draft, setDraft] = useState<Partial<DhcpPool>>({});
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [saving, setSaving] = useState(false);

  const merged = { ...pool, ...draft };
  const dirty = Object.keys(draft).length > 0;

  const set = <K extends keyof DhcpPool>(k: K, v: DhcpPool[K]) => {
    setDraft(d => ({ ...d, [k]: v }));
  };

  const handleSave = async () => {
    setSaving(true);
    try { await onSave(draft); setDraft({}); }
    finally { setSaving(false); }
  };

  const handleDiscard = () => setDraft({});

  const usagePct = stat ? Math.round((stat.used / Math.max(stat.total, 1)) * 100) : 0;

  // Exclude ranges
  const addExclude = () => set("exclude_ranges", [...merged.exclude_ranges, { start: "", end: "" }]);
  const removeExclude = (i: number) => set("exclude_ranges", merged.exclude_ranges.filter((_, idx) => idx !== i));
  const setExclude = (i: number, field: "start" | "end", v: string) => {
    const copy = [...merged.exclude_ranges];
    copy[i] = { ...copy[i], [field]: v };
    set("exclude_ranges", copy);
  };

  // Custom options
  const addCustom = () => set("custom_options", [...merged.custom_options, { code: 0, value: "" }]);
  const removeCustom = (i: number) => set("custom_options", merged.custom_options.filter((_, idx) => idx !== i));
  const setCustom = (i: number, field: "code" | "value", v: string) => {
    const copy = [...merged.custom_options];
    copy[i] = { ...copy[i], [field]: field === "code" ? Number(v) : v };
    set("custom_options", copy);
  };

  return (
    <div className={styles.card}>
      <button type="button" className={styles.poolHeader} onClick={onToggle}>
        <span className={styles.poolChevron} data-open={isOpen}><ChevronIcon /></span>
        <div className={styles.poolInfo}>
          <span className={styles.poolName}>{merged.name || t("dhcp.unnamedPool")}</span>
          <span className={styles.poolRange}>{merged.range_start} – {merged.range_end}</span>
        </div>
        {stat && (
          <>
            <div className={styles.poolBar}>
              <div
                className={styles.poolFill}
                style={{ width: `${usagePct}%` }}
                data-warn={usagePct >= 80 && usagePct < 95}
                data-crit={usagePct >= 95}
              />
            </div>
            <span className={styles.poolUsageText}>{stat.used}/{stat.total}</span>
          </>
        )}
        <span className={styles.poolBadge} data-active={merged.enabled}>
          {merged.enabled ? t("dhcp.active") : t("dhcp.inactive")}
        </span>
      </button>

      <div className={styles.poolBody} data-open={isOpen}>
        <div className={styles.poolInner}>
          {isOpen && (
            <div className={styles.poolContent}>
              <div className={styles.fields}>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.poolName")}</label>
                  <input className={styles.input} value={merged.name} onChange={e => set("name", e.target.value)} placeholder="LAN" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>
                    {t("dhcp.enabled")}
                    <Toggle checked={merged.enabled} onChange={v => set("enabled", v)} label={t("dhcp.enabled")} />
                  </label>
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.poolStart")}</label>
                  <input className={styles.input} value={merged.range_start} onChange={e => set("range_start", e.target.value)} placeholder="192.168.1.100" data-invalid={merged.range_start !== "" && !validIp(merged.range_start)} />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.poolEnd")}</label>
                  <input className={styles.input} value={merged.range_end} onChange={e => set("range_end", e.target.value)} placeholder="192.168.1.250" data-invalid={merged.range_end !== "" && !validIp(merged.range_end)} />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.subnetMask")}</label>
                  <input className={styles.input} value={merged.subnet_mask} onChange={e => set("subnet_mask", e.target.value)} placeholder="255.255.255.0" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.gateway")}</label>
                  <input className={styles.input} value={merged.gateway ?? ""} onChange={e => set("gateway", e.target.value || null)} placeholder="192.168.1.1" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.dnsServers")}</label>
                  <input className={styles.input} value={merged.dns_servers.join(", ")} onChange={e => set("dns_servers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="192.168.1.2" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.domain")}</label>
                  <input className={styles.input} value={merged.domain ?? ""} onChange={e => set("domain", e.target.value || null)} placeholder="lan" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.leaseDuration")}</label>
                  <select className={styles.select} value={Math.round(merged.lease_duration_secs / 3600)} onChange={e => set("lease_duration_secs", Number(e.target.value) * 3600)}>
                    {LEASE_HOURS.map(h => <option key={h} value={h}>{leaseDurLabel(h, t)}</option>)}
                  </select>
                </div>
              </div>

              {/* Exclude ranges */}
              {merged.exclude_ranges.length > 0 && (
                <div style={{ marginTop: 16 }}>
                  <label className={styles.label}>{t("dhcp.excludeRanges")}</label>
                  <div className={styles.excludeList}>
                    {merged.exclude_ranges.map((r, i) => (
                      <div key={i} className={styles.excludeRow}>
                        <input className={styles.input} value={r.start} onChange={e => setExclude(i, "start", e.target.value)} placeholder={t("dhcp.poolStart")} />
                        <span className={styles.muted}>–</span>
                        <input className={styles.input} value={r.end} onChange={e => setExclude(i, "end", e.target.value)} placeholder={t("dhcp.poolEnd")} />
                        <button type="button" className={`${styles.btnIcon} ${styles.btnIconDanger}`} onClick={() => removeExclude(i)}>&times;</button>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Advanced (PXE, NTP, Vendor, Custom) */}
              <button type="button" className={styles.advancedToggle} data-open={showAdvanced} onClick={() => setShowAdvanced(v => !v)}>
                <ChevronIcon />
                {t("dhcp.advanced")}
              </button>

              {showAdvanced && (
                <div className={styles.fields} style={{ marginTop: 12 }}>
                  <div className={styles.field}>
                    <label className={styles.label}>
                      {t("dhcp.nextServer")}
                      <InfoHint label={t("dhcp.nextServer")} text={t("dhcp.nextServerHint")} />
                    </label>
                    <input className={styles.input} value={merged.next_server ?? ""} onChange={e => set("next_server", e.target.value || null)} placeholder="192.168.1.5" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>
                      {t("dhcp.bootFilename")}
                      <InfoHint label={t("dhcp.bootFilename")} text={t("dhcp.bootFilenameHint")} />
                    </label>
                    <input className={styles.input} value={merged.boot_filename ?? ""} onChange={e => set("boot_filename", e.target.value || null)} placeholder="pxelinux.0" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>{t("dhcp.ntpServers")}</label>
                    <input className={styles.input} value={merged.ntp_servers.join(", ")} onChange={e => set("ntp_servers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="pool.ntp.org" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>
                      {t("dhcp.vendorClass")}
                      <InfoHint label={t("dhcp.vendorClass")} text={t("dhcp.vendorClassHint")} />
                    </label>
                    <input className={styles.input} value={merged.vendor_class_match ?? ""} onChange={e => set("vendor_class_match", e.target.value || null)} placeholder="PXEClient" />
                  </div>
                  <div className={`${styles.field} ${styles.fieldFull}`}>
                    <label className={styles.label}>{t("dhcp.customOptions")}</label>
                    {merged.custom_options.map((o, i) => (
                      <div key={i} className={styles.customRow}>
                        <input className={`${styles.input} ${styles.customCode}`} type="number" value={o.code} onChange={e => setCustom(i, "code", e.target.value)} placeholder="Code" />
                        <input className={`${styles.input} ${styles.customValue}`} value={o.value} onChange={e => setCustom(i, "value", e.target.value)} placeholder={t("dhcp.value")} />
                        <button type="button" className={`${styles.btnIcon} ${styles.btnIconDanger}`} onClick={() => removeCustom(i)}>&times;</button>
                      </div>
                    ))}
                    <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={addCustom} style={{ marginTop: 6, width: "fit-content" }}>+ {t("dhcp.addOption")}</button>
                  </div>
                </div>
              )}

              <div className={styles.poolFooter}>
                <button type="button" className={styles.btnSecondary} onClick={() => addExclude()} style={{ fontSize: "0.8rem" }}>+ {t("dhcp.addExclude")}</button>
                <span style={{ flex: 1 }} />
                {dirty && (
                  <>
                    <button type="button" className={styles.btnSecondary} onClick={handleDiscard}>{t("dhcp.discard")}</button>
                    <button type="button" className={styles.btnPrimary} onClick={handleSave} disabled={saving}>{t("dhcp.save")}</button>
                  </>
                )}
                <button type="button" className={`${styles.btnDanger} ${styles.btnSmall}`} onClick={onDelete}>{t("dhcp.deletePool")}</button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

// ── Main Component ──────────────────────────────────────────────────

export function JustDhcp() {
  const { t, locale } = useI18n();
  const { settings } = useSettings();
  const enabled = settings.modules?.justDhcp?.enabled ?? false;

  const [view, setView] = useState<DhcpView | null>(null);
  const [pools, setPools] = useState<DhcpPool[]>([]);
  const [leases, setLeases] = useState<Lease[]>([]);
  const [events, setEvents] = useState<DhcpEvent[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  // Config state
  const [iface, setIface] = useState("");
  const [conflictDetection, setConflictDetection] = useState(false);
  const [dnsRegistration, setDnsRegistration] = useState(false);

  // Pool accordion
  const [openPoolId, setOpenPoolId] = useState<string | null>(null);
  const [addingPool, setAddingPool] = useState(false);

  // Lease filters
  const [leaseSearch, setLeaseSearch] = useState("");
  const [leasePoolFilter, setLeasePoolFilter] = useState("");

  // Event filters
  const [eventPoolFilter, setEventPoolFilter] = useState("");
  const [eventTypeFilter, setEventTypeFilter] = useState("");
  const [eventOffset, setEventOffset] = useState(0);
  const [hasMoreEvents, setHasMoreEvents] = useState(true);

  // Static lease add (pool default)
  const [newPoolId, setNewPoolId] = useState("");

  // Confirm dialog
  const [confirm, setConfirm] = useState<{ title: string; body: string; action: () => Promise<void> } | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);

  // ── Load ───────────────────────────────────────────────────────

  const load = useCallback(async () => {
    try {
      const data = await fetchDhcp();
      setView(data);
      setIface(data.interface);
      setConflictDetection(data.conflict_detection);
      setDnsRegistration(data.dns_registration);
      setLeases(data.leases);
      setEvents(data.events);
      setPools(data.pools);
      if (!newPoolId && data.pools.length > 0) setNewPoolId(data.pools[0].id);
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { load(); }, [load]);

  // ── Config handlers ────────────────────────────────────────────

  const saveConfig = async (patch: Partial<Pick<DhcpView, "enabled" | "interface" | "conflict_detection" | "dns_registration">>) => {
    setError("");
    try { await putConfig(patch); }
    catch (e) { setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e)); }
  };

  const handleToggleConflict = (v: boolean) => {
    setConflictDetection(v);
    saveConfig({ conflict_detection: v });
  };

  const handleToggleDns = (v: boolean) => {
    setDnsRegistration(v);
    saveConfig({ dns_registration: v });
  };

  // ── Pool CRUD ──────────────────────────────────────────────────

  const handleCreatePool = async (poolData: Omit<DhcpPool, "id">) => {
    setError("");
    try {
      await createPool(poolData);
      setAddingPool(false);
      await load();
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  const handleUpdatePool = async (id: string, fields: Partial<DhcpPool>) => {
    setError("");
    try {
      await updatePool(id, fields);
      await load();
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  const handleDeletePool = (id: string, name: string) => {
    setConfirm({
      title: t("dhcp.deletePoolConfirmTitle"),
      body: t("dhcp.deletePoolConfirmBody", { name }),
      action: async () => {
        await deletePool(id);
        await load();
      },
    });
  };

  // ── Lease actions ──────────────────────────────────────────────

  const handleDeleteLease = (mac: string) => {
    setConfirm({
      title: t("dhcp.leasesDelete"),
      body: t("dhcp.deleteLeaseConfirm", { mac }),
      action: async () => { await deleteLease(mac); await load(); },
    });
  };

  const handleMakeStatic = async (mac: string) => {
    setError("");
    try { await makeStatic(mac); await load(); }
    catch (e) { setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e)); }
  };

  // ── Event loading ──────────────────────────────────────────────

  const loadMoreEvents = async () => {
    const next = eventOffset + 50;
    try {
      const more = await fetchEvents(50, next, eventPoolFilter || undefined);
      if (more.length < 50) setHasMoreEvents(false);
      setEvents(prev => [...prev, ...more]);
      setEventOffset(next);
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  // ── Filtered views ─────────────────────────────────────────────

  const staticLeases = useMemo(() => leases.filter(l => l.is_static), [leases]);
  const activeLeases = useMemo(() => {
    let list = leases.filter(l => !l.is_static);
    if (leasePoolFilter) list = list.filter(l => l.pool_id === leasePoolFilter);
    if (leaseSearch) {
      const q = leaseSearch.toLowerCase();
      list = list.filter(l =>
        l.mac.toLowerCase().includes(q) ||
        l.ip.includes(q) ||
        (l.hostname ?? "").toLowerCase().includes(q)
      );
    }
    return list;
  }, [leases, leasePoolFilter, leaseSearch]);

  const filteredEvents = useMemo(() => {
    let list = events;
    if (eventPoolFilter) list = list.filter(e => e.pool_id === eventPoolFilter);
    if (eventTypeFilter) list = list.filter(e => e.event_type === eventTypeFilter);
    return list;
  }, [events, eventPoolFilter, eventTypeFilter]);

  const poolNameMap = useMemo(() => {
    const m = new Map<string, string>();
    pools.forEach(p => m.set(p.id, p.name));
    return m;
  }, [pools]);

  // ── Stats ──────────────────────────────────────────────────────

  const totalUsed = view ? view.pool_stats.reduce((s, p) => s + p.used, 0) : 0;
  const totalFree = view ? view.pool_stats.reduce((s, p) => s + p.available, 0) : 0;
  const totalAddresses = totalUsed + totalFree;

  // ── Confirm dialog handler ─────────────────────────────────────

  const runConfirm = async () => {
    if (!confirm) return;
    setConfirmBusy(true);
    try { await confirm.action(); }
    catch (e) { setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e)); }
    finally { setConfirmBusy(false); setConfirm(null); }
  };

  // ── Render ─────────────────────────────────────────────────────

  if (!enabled) {
    return (
      <div className={styles.page}>
        <div className={styles.off}>
          <NetworkIcon />
          <span>{t("dhcp.off")}</span>
        </div>
      </div>
    );
  }

  if (loading) {
    return <div className={styles.page}><div className={styles.loading}>{t("dhcp.loading")}</div></div>;
  }

  return (
    <div className={styles.page}>
      {/* Header */}
      <div className={styles.header}>
        <div className={styles.headerLeft}>
          <span className={styles.headerIcon}>{ICONS.justdhcp}</span>
          <h2 className={styles.title}>JustDHCP</h2>
        </div>
        <div className={styles.headerRight}>
          <span className={styles.toggleRow}>
            {t("dhcp.enabled")}
            <Toggle checked={view?.enabled ?? false} onChange={v => saveConfig({ enabled: v })} label={t("dhcp.enabled")} />
          </span>
        </div>
      </div>

      <p className={styles.lead}>{t("dhcp.lead")}</p>

      {error && <div className={styles.error}>{error}</div>}

      {/* Global config bar */}
      <div className={styles.configBar}>
        <div className={styles.configItem}>
          <span>{t("dhcp.interface")}</span>
          <select value={iface} onChange={e => { setIface(e.target.value); saveConfig({ interface: e.target.value }); }}>
            <option value={iface}>{iface || "eth0"}</option>
          </select>
        </div>
        <div className={styles.configSep} />
        <div className={styles.configItem}>
          <span>{t("dhcp.conflictDetection")}</span>
          <Toggle checked={conflictDetection} onChange={handleToggleConflict} label={t("dhcp.conflictDetection")} />
        </div>
        <div className={styles.configSep} />
        <div className={styles.configItem}>
          <span>{t("dhcp.dnsRegistration")}</span>
          <Toggle checked={dnsRegistration} onChange={handleToggleDns} label={t("dhcp.dnsRegistration")} />
        </div>
      </div>

      {/* Stats */}
      <div className={styles.statsRow}>
        <div className={styles.stat}>
          <div className={styles.statLabel}>{t("dhcp.totalAddresses")}</div>
          <div className={`${styles.statVal} ${styles.statAccent}`}>{totalUsed} / {totalAddresses}</div>
        </div>
        <div className={styles.stat}>
          <div className={styles.statLabel}>{t("dhcp.poolCount")}</div>
          <div className={styles.statVal}>{pools.length}</div>
        </div>
        <div className={styles.stat}>
          <div className={styles.statLabel}>{t("dhcp.leases")}</div>
          <div className={styles.statVal}>{activeLeases.length}</div>
        </div>
        <div className={styles.stat}>
          <div className={styles.statLabel}>{t("dhcp.staticLeases")}</div>
          <div className={styles.statVal}>{staticLeases.length}</div>
        </div>
      </div>

      {/* ── Pools ──────────────────────────────────────────────── */}
      <div className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>{t("dhcp.pools")}</h3>
          <div className={styles.sectionActions}>
            <button type="button" className={`${styles.btnPrimary} ${styles.btnSmall}`} onClick={() => setAddingPool(true)}>
              <PlusIcon /> {t("dhcp.addPool")}
            </button>
          </div>
        </div>

        {pools.length === 0 && !addingPool && (
          <div className={styles.card}>
            <div className={styles.empty}>
              <NetworkIcon />
              <div className={styles.emptyTitle}>{t("dhcp.noPoolsTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noPoolsSub")}</div>
            </div>
          </div>
        )}

        {pools.map(pool => (
          <PoolEditor
            key={pool.id}
            pool={pool}
            stat={view?.pool_stats.find(s => s.pool_id === pool.id)}
            isOpen={openPoolId === pool.id}
            onToggle={() => setOpenPoolId(openPoolId === pool.id ? null : pool.id)}
            onSave={fields => handleUpdatePool(pool.id, fields)}
            onDelete={() => handleDeletePool(pool.id, pool.name)}
            t={t}
          />
        ))}

        {addingPool && (
          <NewPoolCard
            t={t}
            onCreate={handleCreatePool}
            onCancel={() => setAddingPool(false)}
          />
        )}
      </div>

      {/* ── Static Leases ──────────────────────────────────────── */}
      <div className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>{t("dhcp.staticLeases")}</h3>
        </div>
        <div className={styles.card}>
          {staticLeases.length === 0 ? (
            <div className={styles.empty}>
              <div className={styles.emptyTitle}>{t("dhcp.noStaticTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noStaticSub")}</div>
            </div>
          ) : (
            <div className={styles.tableWrap}>
              <table className={styles.table}>
                <thead>
                  <tr>
                    <th>{t("dhcp.staticMac")}</th>
                    <th>{t("dhcp.staticIp")}</th>
                    <th>{t("dhcp.staticHostname")}</th>
                    <th>{t("dhcp.pool")}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {staticLeases.map(l => (
                    <tr key={l.mac}>
                      <td className={styles.mono}>{l.mac}</td>
                      <td className={styles.mono}>{l.ip}</td>
                      <td>{l.hostname ?? ""}</td>
                      <td>{poolNameMap.get(l.pool_id) ?? l.pool_id}</td>
                      <td>
                        <button type="button" className={`${styles.btnIcon} ${styles.btnIconDanger}`} onClick={() => handleDeleteLease(l.mac)} title={t("dhcp.leasesDelete")}>
                          <TrashIcon />
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </div>

      {/* ── Active Leases ──────────────────────────────────────── */}
      <div className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>{t("dhcp.leases")}</h3>
        </div>
        <div className={styles.card}>
          <div className={styles.filterBar}>
            <input
              className={styles.search}
              value={leaseSearch}
              onChange={e => setLeaseSearch(e.target.value)}
              placeholder={t("dhcp.searchLeases")}
            />
            <select className={styles.filterSelect} value={leasePoolFilter} onChange={e => setLeasePoolFilter(e.target.value)}>
              <option value="">{t("dhcp.allPools")}</option>
              {pools.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </div>

          {activeLeases.length === 0 ? (
            <div className={styles.empty}>
              <div className={styles.emptyTitle}>{t("dhcp.noLeasesTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noLeasesSub")}</div>
            </div>
          ) : (
            <div className={styles.tableWrap}>
              <table className={styles.table}>
                <thead>
                  <tr>
                    <th>{t("dhcp.leasesIp")}</th>
                    <th>{t("dhcp.leasesMac")}</th>
                    <th>{t("dhcp.leasesHostname")}</th>
                    <th>{t("dhcp.pool")}</th>
                    <th>{t("dhcp.leasesGranted")}</th>
                    <th>{t("dhcp.leasesExpires")}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {activeLeases.map(l => (
                    <tr key={l.mac} className={leaseRemainingPct(l) < 0.1 ? styles.leaseExpiring : undefined}>
                      <td className={styles.mono}>{l.ip}</td>
                      <td className={styles.mono}>{l.mac}</td>
                      <td>{l.hostname ?? ""}</td>
                      <td>{poolNameMap.get(l.pool_id) ?? l.pool_id}</td>
                      <td>{formatTs(l.granted_at, locale)}</td>
                      <td>{formatDuration(Math.max(0, leaseExpiry(l) - Date.now() / 1000))}</td>
                      <td style={{ display: "flex", gap: 6 }}>
                        <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={() => handleMakeStatic(l.mac)} title={t("dhcp.makeStatic")}>
                          {t("dhcp.static")}
                        </button>
                        <button type="button" className={`${styles.btnIcon} ${styles.btnIconDanger}`} onClick={() => handleDeleteLease(l.mac)} title={t("dhcp.leasesDelete")}>
                          <TrashIcon />
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </div>

      {/* ── Event Log ──────────────────────────────────────────── */}
      <div className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>{t("dhcp.events")}</h3>
        </div>
        <div className={styles.card}>
          <div className={styles.filterBar}>
            <select className={styles.filterSelect} value={eventPoolFilter} onChange={e => { setEventPoolFilter(e.target.value); setEventOffset(0); setHasMoreEvents(true); }}>
              <option value="">{t("dhcp.allPools")}</option>
              {pools.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
            <select className={styles.filterSelect} value={eventTypeFilter} onChange={e => setEventTypeFilter(e.target.value)}>
              <option value="">{t("dhcp.allTypes")}</option>
              {["discover", "offer", "request", "ack", "nak", "release", "decline", "expire", "conflict"].map(et => (
                <option key={et} value={et}>{et.toUpperCase()}</option>
              ))}
            </select>
          </div>

          {filteredEvents.length === 0 ? (
            <div className={styles.empty}>
              <div className={styles.emptyTitle}>{t("dhcp.noEventsTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noEventsSub")}</div>
            </div>
          ) : (
            <>
              <div className={styles.tableWrap}>
                <table className={styles.table}>
                  <thead>
                    <tr>
                      <th>{t("dhcp.eventTime")}</th>
                      <th>{t("dhcp.eventType")}</th>
                      <th>{t("dhcp.leasesMac")}</th>
                      <th>{t("dhcp.leasesIp")}</th>
                      <th>{t("dhcp.pool")}</th>
                      <th>{t("dhcp.eventDetails")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredEvents.map((ev, i) => (
                      <tr key={`${ev.timestamp}-${ev.mac}-${i}`}>
                        <td style={{ whiteSpace: "nowrap" }}>{formatTs(ev.timestamp, locale)}</td>
                        <td><span className={styles.evtBadge} data-type={ev.event_type}>{ev.event_type.toUpperCase()}</span></td>
                        <td className={styles.mono}>{ev.mac}</td>
                        <td className={styles.mono}>{ev.ip}</td>
                        <td>{poolNameMap.get(ev.pool_id) ?? ev.pool_id}</td>
                        <td style={{ maxWidth: 200, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{ev.details ?? ""}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {hasMoreEvents && (
                <div className={styles.loadMore}>
                  <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={loadMoreEvents}>
                    {t("dhcp.loadMore")}
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </div>

      {/* Confirm dialog */}
      {confirm && (
        <ConfirmDialog
          title={confirm.title}
          body={confirm.body}
          confirmLabel={t("dhcp.confirm")}
          cancelLabel={t("dhcp.cancel")}
          busy={confirmBusy}
          onConfirm={runConfirm}
          onCancel={() => setConfirm(null)}
        />
      )}
    </div>
  );
}

// ── New Pool Card ───────────────────────────────────────────────────

function NewPoolCard({ t, onCreate, onCancel }: {
  t: (k: MessageKey, vars?: Record<string, string | number>) => string;
  onCreate: (pool: Omit<DhcpPool, "id">) => Promise<void>;
  onCancel: () => void;
}) {
  const [draft, setDraft] = useState(emptyPool());
  const [saving, setSaving] = useState(false);

  const set = <K extends keyof Omit<DhcpPool, "id">>(k: K, v: Omit<DhcpPool, "id">[K]) => {
    setDraft(d => ({ ...d, [k]: v }));
  };

  const canSave = draft.name.trim() !== "" && validIp(draft.range_start) && validIp(draft.range_end);

  const handleSubmit = async () => {
    if (!canSave) return;
    setSaving(true);
    try { await onCreate(draft); }
    finally { setSaving(false); }
  };

  return (
    <div className={styles.card}>
      <div className={styles.poolContent} style={{ padding: 20 }}>
        <div className={styles.fields}>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.poolName")}</label>
            <input className={styles.input} value={draft.name} onChange={e => set("name", e.target.value)} placeholder="VLAN10" autoFocus />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>
              {t("dhcp.enabled")}
              <Toggle checked={draft.enabled} onChange={v => set("enabled", v)} label={t("dhcp.enabled")} />
            </label>
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.poolStart")}</label>
            <input className={styles.input} value={draft.range_start} onChange={e => set("range_start", e.target.value)} placeholder="192.168.1.100" data-invalid={draft.range_start !== "" && !validIp(draft.range_start)} />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.poolEnd")}</label>
            <input className={styles.input} value={draft.range_end} onChange={e => set("range_end", e.target.value)} placeholder="192.168.1.250" data-invalid={draft.range_end !== "" && !validIp(draft.range_end)} />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.subnetMask")}</label>
            <input className={styles.input} value={draft.subnet_mask} onChange={e => set("subnet_mask", e.target.value)} placeholder="255.255.255.0" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.gateway")}</label>
            <input className={styles.input} value={draft.gateway ?? ""} onChange={e => set("gateway", e.target.value || null)} placeholder="192.168.1.1" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.dnsServers")}</label>
            <input className={styles.input} value={draft.dns_servers.join(", ")} onChange={e => set("dns_servers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="192.168.1.2" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.leaseDuration")}</label>
            <select className={styles.select} value={Math.round(draft.lease_duration_secs / 3600)} onChange={e => set("lease_duration_secs", Number(e.target.value) * 3600)}>
              {LEASE_HOURS.map(h => <option key={h} value={h}>{leaseDurLabel(h, t)}</option>)}
            </select>
          </div>
        </div>
        <div className={styles.poolFooter}>
          <span style={{ flex: 1 }} />
          <button type="button" className={styles.btnSecondary} onClick={onCancel}>{t("dhcp.cancel")}</button>
          <button type="button" className={styles.btnPrimary} onClick={handleSubmit} disabled={saving || !canSave}>{t("dhcp.addPool")}</button>
        </div>
      </div>
    </div>
  );
}
