import { useCallback, useEffect, useMemo, useState } from "react";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { InfoHint } from "../components/InfoHint";
import { Toggle } from "../components/Toggle";
import { ICONS } from "../lib/icons";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { useSettings } from "../state/settings";
import { macVendor } from "../lib/macVendor";
import styles from "./JustDhcp.module.css";

// ── Types (new multi-pool API) ──────────────────────────────────────

interface DhcpPool {
  id: string;
  name: string;
  enabled: boolean;
  rangeStart: string;
  rangeEnd: string;
  excludeRanges: { start: string; end: string }[];
  subnetMask: string;
  gateway: string | null;
  dnsServers: string[];
  domain: string | null;
  leaseDurationSecs: number;
  nextServer: string | null;
  bootFilename: string | null;
  ntpServers: string[];
  customOptions: { code: number; value: string }[];
  vendorClassMatch: string | null;
}

interface Lease {
  mac: string;
  ip: string;
  hostname: string | null;
  grantedAt: number;
  expiresAt: number;
  remainingSecs: number;
  isStatic: boolean;
  poolId: string;
}

interface DhcpEvent {
  timestamp: number;
  eventType: "discover" | "offer" | "request" | "ack" | "nak" | "release" | "decline" | "expired" | "static_assign" | "conflict";
  mac: string;
  ip: string;
  hostname: string | null;
  poolId: string;
  details: string | null;
}

interface PoolStat {
  poolId: string;
  poolName: string;
  total: number;
  used: number;
  available: number;
}

interface DhcpView {
  netMode: "native" | "host" | "ownAddress" | "bridge";
  netUsable: boolean;
  serving: boolean;
  interfaces: string[];
  conflictDetectionWorking: boolean;
  enabled: boolean;
  interface: string;
  conflictDetection: boolean;
  dnsRegistration: boolean;
  pools: DhcpPool[];
  staticLeases: { mac: string; ip: string; hostname: string | null; hostnamePinned: boolean; poolId: string | null }[];
  leases: Lease[];
  events: DhcpEvent[];
  poolStats: PoolStat[];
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
  return l.expiresAt;
}

function leaseRemainingPct(l: Lease): number {
  const total = l.expiresAt - l.grantedAt;
  if (total <= 0) return 0;
  const now = Date.now() / 1000;
  const remaining = l.expiresAt - now;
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
    rangeStart: "",
    rangeEnd: "",
    excludeRanges: [],
    subnetMask: "255.255.255.0",
    gateway: null,
    dnsServers: [],
    domain: null,
    leaseDurationSecs: 86400,
    nextServer: null,
    bootFilename: null,
    ntpServers: [],
    customOptions: [],
    vendorClassMatch: null,
  };
}

// ── Fetcher wrappers (new endpoints) ────────────────────────────────

async function fetchDhcp(signal?: AbortSignal): Promise<DhcpView> {
  const r = await fetch("/api/dhcp", { signal });
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

async function putConfig(body: Partial<Pick<DhcpView, "enabled" | "interface" | "conflictDetection" | "dnsRegistration">>): Promise<void> {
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

async function fetchEvents(limit: number, offset: number, poolId?: string, from?: number, to?: number, eventType?: string): Promise<DhcpEvent[]> {
  const p = new URLSearchParams({ limit: String(limit), offset: String(offset) });
  if (poolId) p.set("pool", poolId);
  if (from) p.set("from", String(from));
  if (to) p.set("to", String(to));
  if (eventType) p.set("eventType", eventType);
  const r = await fetch(`/api/dhcp/events?${p}`);
  if (!r.ok) throw new Error(await r.text());
  return r.json();
}

async function createStatic(body: { mac: string; ip: string; hostname?: string; hostnamePinned?: boolean; poolId?: string }): Promise<void> {
  const r = await fetch("/api/dhcp/static", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(await r.text());
}

async function updateStaticLease(mac: string, body: { mac: string; ip: string; hostname?: string; hostnamePinned?: boolean; poolId?: string }): Promise<void> {
  const r = await fetch(`/api/dhcp/static/${encodeURIComponent(mac)}`, {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!r.ok) throw new Error(await r.text());
}

async function deleteStaticLease(mac: string): Promise<void> {
  const r = await fetch(`/api/dhcp/static/${encodeURIComponent(mac)}`, { method: "DELETE" });
  if (!r.ok) throw new Error(await r.text());
}

function exportLeases(): void {
  window.open("/api/dhcp/leases/export", "_blank");
}

const MAC_RE = /^([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}$/;
function validMac(v: string): boolean { return MAC_RE.test(v); }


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

const PinIcon = ({ pinned }: { pinned: boolean }) => (
  <svg viewBox="0 0 24 24" fill={pinned ? "currentColor" : "none"} stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" style={{ width: 16, height: 16, opacity: pinned ? 1 : 0.35 }}>
    <path d="M12 17v5M9 11V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v7" />
    <path d="M7 11h10l-1 4H8z" />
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
  const addExclude = () => set("excludeRanges", [...merged.excludeRanges, { start: "", end: "" }]);
  const removeExclude = (i: number) => set("excludeRanges", merged.excludeRanges.filter((_, idx) => idx !== i));
  const setExclude = (i: number, field: "start" | "end", v: string) => {
    const copy = [...merged.excludeRanges];
    copy[i] = { ...copy[i], [field]: v };
    set("excludeRanges", copy);
  };

  // Custom options
  const addCustom = () => set("customOptions", [...merged.customOptions, { code: 0, value: "" }]);
  const removeCustom = (i: number) => set("customOptions", merged.customOptions.filter((_, idx) => idx !== i));
  const setCustom = (i: number, field: "code" | "value", v: string) => {
    const copy = [...merged.customOptions];
    copy[i] = { ...copy[i], [field]: field === "code" ? Number(v) : v };
    set("customOptions", copy);
  };

  return (
    <div className={styles.card}>
      <button type="button" className={styles.poolHeader} onClick={onToggle}>
        <span className={styles.poolChevron} data-open={isOpen}><ChevronIcon /></span>
        <div className={styles.poolInfo}>
          <span className={styles.poolName}>{merged.name || t("dhcp.unnamedPool")}</span>
          <span className={styles.poolRange}>{merged.rangeStart} – {merged.rangeEnd}</span>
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
                  <input className={styles.input} value={merged.rangeStart} onChange={e => set("rangeStart", e.target.value)} placeholder="192.168.1.100" data-invalid={merged.rangeStart !== "" && !validIp(merged.rangeStart)} />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.poolEnd")}</label>
                  <input className={styles.input} value={merged.rangeEnd} onChange={e => set("rangeEnd", e.target.value)} placeholder="192.168.1.250" data-invalid={merged.rangeEnd !== "" && !validIp(merged.rangeEnd)} />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.subnetMask")}</label>
                  <input className={styles.input} value={merged.subnetMask} onChange={e => set("subnetMask", e.target.value)} placeholder="255.255.255.0" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.gateway")}</label>
                  <input className={styles.input} value={merged.gateway ?? ""} onChange={e => set("gateway", e.target.value || null)} placeholder="192.168.1.1" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.dnsServers")}</label>
                  <input className={styles.input} value={merged.dnsServers.join(", ")} onChange={e => set("dnsServers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="192.168.1.2" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.domain")}</label>
                  <input className={styles.input} value={merged.domain ?? ""} onChange={e => set("domain", e.target.value || null)} placeholder="lan" />
                </div>
                <div className={styles.field}>
                  <label className={styles.label}>{t("dhcp.leaseDuration")}</label>
                  <select className={styles.select} value={Math.round(merged.leaseDurationSecs / 3600)} onChange={e => set("leaseDurationSecs", Number(e.target.value) * 3600)}>
                    {LEASE_HOURS.map(h => <option key={h} value={h}>{leaseDurLabel(h, t)}</option>)}
                  </select>
                </div>
              </div>

              {/* Exclude ranges */}
              {merged.excludeRanges.length > 0 && (
                <div style={{ marginTop: 16 }}>
                  <label className={styles.label}>{t("dhcp.excludeRanges")}</label>
                  <div className={styles.excludeList}>
                    {merged.excludeRanges.map((r, i) => (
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
                    <input className={styles.input} value={merged.nextServer ?? ""} onChange={e => set("nextServer", e.target.value || null)} placeholder="192.168.1.5" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>
                      {t("dhcp.bootFilename")}
                      <InfoHint label={t("dhcp.bootFilename")} text={t("dhcp.bootFilenameHint")} />
                    </label>
                    <input className={styles.input} value={merged.bootFilename ?? ""} onChange={e => set("bootFilename", e.target.value || null)} placeholder="pxelinux.0" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>{t("dhcp.ntpServers")}</label>
                    <input className={styles.input} value={merged.ntpServers.join(", ")} onChange={e => set("ntpServers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="pool.ntp.org" />
                  </div>
                  <div className={styles.field}>
                    <label className={styles.label}>
                      {t("dhcp.vendorClass")}
                      <InfoHint label={t("dhcp.vendorClass")} text={t("dhcp.vendorClassHint")} />
                    </label>
                    <input className={styles.input} value={merged.vendorClassMatch ?? ""} onChange={e => set("vendorClassMatch", e.target.value || null)} placeholder="PXEClient" />
                  </div>
                  <div className={`${styles.field} ${styles.fieldFull}`}>
                    <label className={styles.label}>{t("dhcp.customOptions")}</label>
                    {merged.customOptions.map((o, i) => (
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
  const eventLabel = (et: string) => t(`dhcp.event.${et}` as Parameters<typeof t>[0]);
  const [eventTypeFilter, setEventTypeFilter] = useState("");
  const [eventOffset, setEventOffset] = useState(0);
  const [hasMoreEvents, setHasMoreEvents] = useState(true);
  const [eventFrom, setEventFrom] = useState("");
  const [eventTo, setEventTo] = useState("");

  // Static lease add (pool default)
  const [newPoolId, setNewPoolId] = useState("");
  const [addingStatic, setAddingStatic] = useState(false);
  const [editingStaticMac, setEditingStaticMac] = useState<string | null>(null);
  const [staticDraft, setStaticDraft] = useState({ mac: "", ip: "", hostname: "", poolId: "" });

  // Lease sort
  type SortKey = "ip" | "mac" | "hostname" | "poolId" | "grantedAt" | "expiresAt";
  const [sortKey, setSortKey] = useState<SortKey>("ip");
  const [sortAsc, setSortAsc] = useState(true);

  // Auto-refresh
  const [autoRefresh, setAutoRefresh] = useState(false);

  // Confirm dialog
  const [confirm, setConfirm] = useState<{ title: string; body: string; action: () => Promise<void> } | null>(null);
  const [confirmBusy, setConfirmBusy] = useState(false);

  // ── Load ───────────────────────────────────────────────────────

  const load = useCallback(async () => {
    try {
      const data = await fetchDhcp();
      setView(data);
      setIface(data.interface);
      setConflictDetection(data.conflictDetection);
      setDnsRegistration(data.dnsRegistration);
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

  // Auto-refresh alle 5 Sekunden
  useEffect(() => {
    if (!autoRefresh) return;
    const id = setInterval(load, 5000);
    return () => clearInterval(id);
  }, [autoRefresh, load]);

  // ── Config handlers ────────────────────────────────────────────

  const saveConfig = async (patch: Partial<Pick<DhcpView, "enabled" | "interface" | "conflictDetection" | "dnsRegistration">>) => {
    setError("");
    try { await putConfig(patch); }
    catch (e) { setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e)); }
  };

  const handleToggleConflict = (v: boolean) => {
    setConflictDetection(v);
    saveConfig({ conflictDetection: v });
  };

  const handleToggleDns = (v: boolean) => {
    setDnsRegistration(v);
    saveConfig({ dnsRegistration: v });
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

  // ── Static CRUD ────────────────────────────────────────────────

  const handleCreateStatic = async () => {
    setError("");
    try {
      await createStatic({
        mac: staticDraft.mac,
        ip: staticDraft.ip,
        hostname: staticDraft.hostname || undefined,
        poolId: staticDraft.poolId || undefined,
      });
      setAddingStatic(false);
      setStaticDraft({ mac: "", ip: "", hostname: "", poolId: "" });
      await load();
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  const handleUpdateStatic = async () => {
    if (!editingStaticMac) return;
    setError("");
    try {
      const origHostname = leases.find(l => l.mac === editingStaticMac)?.hostname ?? "";
      const hostnameChanged = (staticDraft.hostname || "") !== (origHostname || "");
      await updateStaticLease(editingStaticMac, {
        mac: editingStaticMac,
        ip: staticDraft.ip,
        hostname: staticDraft.hostname || undefined,
        hostnamePinned: hostnameChanged ? true : undefined,
        poolId: staticDraft.poolId || undefined,
      });
      setEditingStaticMac(null);
      setStaticDraft({ mac: "", ip: "", hostname: "", poolId: "" });
      await load();
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  const handleDeleteStatic = (mac: string) => {
    setConfirm({
      title: t("dhcp.deleteStatic"),
      body: t("dhcp.deleteStaticConfirm", { mac }),
      action: async () => { await deleteStaticLease(mac); await load(); },
    });
  };

  const startEditStatic = (l: Lease) => {
    setEditingStaticMac(l.mac);
    setStaticDraft({ mac: l.mac, ip: l.ip, hostname: l.hostname ?? "", poolId: l.poolId });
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

  const poolNameMap = useMemo(() => {
    const m = new Map<string, string>();
    pools.forEach(p => m.set(p.id, p.name));
    return m;
  }, [pools]);

  const staticLeases = useMemo(() => leases.filter(l => l.isStatic), [leases]);

  const pinnedMap = useMemo(() => {
    const m = new Map<string, boolean>();
    if (view) view.staticLeases.forEach(s => m.set(s.mac, s.hostnamePinned));
    return m;
  }, [view]);

  const togglePin = async (mac: string, currentlyPinned: boolean) => {
    setError("");
    const sl = view?.staticLeases.find(s => s.mac === mac);
    if (!sl) return;
    try {
      await updateStaticLease(mac, {
        mac, ip: sl.ip, hostname: sl.hostname ?? undefined,
        hostnamePinned: !currentlyPinned, poolId: sl.poolId ?? undefined,
      });
      await load();
    } catch (e) {
      setError(typeof e === "object" && e !== null && "message" in e ? (e as Error).message : String(e));
    }
  };

  const activeLeases = useMemo(() => {
    let list = leases.filter(l => !l.isStatic);
    if (leasePoolFilter) list = list.filter(l => l.poolId === leasePoolFilter);
    if (leaseSearch) {
      const q = leaseSearch.toLowerCase();
      list = list.filter(l =>
        l.mac.toLowerCase().includes(q) ||
        l.ip.includes(q) ||
        (l.hostname ?? "").toLowerCase().includes(q)
      );
    }
    list.sort((a, b) => {
      let va: string | number, vb: string | number;
      switch (sortKey) {
        case "ip": va = a.ip.split(".").map(o => o.padStart(3, "0")).join(""); vb = b.ip.split(".").map(o => o.padStart(3, "0")).join(""); break;
        case "mac": va = a.mac; vb = b.mac; break;
        case "hostname": va = (a.hostname ?? "").toLowerCase(); vb = (b.hostname ?? "").toLowerCase(); break;
        case "poolId": va = poolNameMap.get(a.poolId) ?? a.poolId; vb = poolNameMap.get(b.poolId) ?? b.poolId; break;
        case "grantedAt": va = a.grantedAt; vb = b.grantedAt; break;
        case "expiresAt": va = a.expiresAt; vb = b.expiresAt; break;
        default: va = a.ip; vb = b.ip;
      }
      if (va < vb) return sortAsc ? -1 : 1;
      if (va > vb) return sortAsc ? 1 : -1;
      return 0;
    });
    return list;
  }, [leases, leasePoolFilter, leaseSearch, sortKey, sortAsc, poolNameMap]);

  const filteredEvents = useMemo(() => {
    let list = events;
    if (eventPoolFilter) list = list.filter(e => e.poolId === eventPoolFilter);
    if (eventTypeFilter) list = list.filter(e => e.eventType === eventTypeFilter);
    if (eventFrom) {
      const fromTs = new Date(eventFrom).getTime() / 1000;
      list = list.filter(e => e.timestamp >= fromTs);
    }
    if (eventTo) {
      const toTs = new Date(eventTo).getTime() / 1000;
      list = list.filter(e => e.timestamp <= toTs);
    }
    return list;
  }, [events, eventPoolFilter, eventTypeFilter, eventFrom, eventTo]);

  // ── Stats ──────────────────────────────────────────────────────

  const toggleSort = (key: SortKey) => {
    if (sortKey === key) setSortAsc(a => !a);
    else { setSortKey(key); setSortAsc(true); }
  };
  const sortArrow = (key: SortKey) => sortKey === key ? (sortAsc ? " \u25B2" : " \u25BC") : "";

  const totalUsed = view ? view.poolStats.reduce((s, p) => s + p.used, 0) : 0;
  const totalFree = view ? view.poolStats.reduce((s, p) => s + p.available, 0) : 0;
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
            <Toggle
              checked={view?.enabled ?? false}
              disabled={view ? !view.netUsable && !view.enabled : false}
              onChange={v => saveConfig({ enabled: v })}
              label={t("dhcp.enabled")}
            />
          </span>
        </div>
      </div>

      <p className={styles.lead}>{t("dhcp.lead")}</p>

      {view && !view.netUsable && (
        <div className={styles.error}>
          <strong>{t("dhcp.netBlocked")}</strong>
          {t("dhcp.netBlockedText")}
        </div>
      )}

      {view?.netMode === "ownAddress" && (
        <div className={styles.notice}>{t("dhcp.netOwn")}</div>
      )}

      {view?.enabled && view.netUsable && !view.serving && (
        <div className={styles.notice}>{t("dhcp.notServing")}</div>
      )}

      {view?.enabled && !view.conflictDetectionWorking && (
        <div className={styles.notice}>{t("dhcp.probeBlocked")}</div>
      )}

      {error && <div className={styles.error}>{error}</div>}

      {/* Global config bar */}
      <div className={styles.configBar}>
        <div className={styles.configItem}>
          <span>{t("dhcp.interface")}</span>
          <select
            title={t("dhcp.interfaceHint")}
            value={iface}
            onChange={e => { setIface(e.target.value); saveConfig({ interface: e.target.value }); }}
          >
            {(view?.interfaces?.length ? view.interfaces : [iface || "eth0"]).map(name => (
              <option key={name} value={name}>{name}</option>
            ))}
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
              <div className={styles.emptyIcon}><NetworkIcon /></div>
              <div className={styles.emptyTitle}>{t("dhcp.noPoolsTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noPoolsSub")}</div>
            </div>
          </div>
        )}

        {pools.map(pool => (
          <PoolEditor
            key={pool.id}
            pool={pool}
            stat={view?.poolStats.find(s => s.poolId === pool.id)}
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
          <div className={styles.sectionActions}>
            <button type="button" className={`${styles.btnPrimary} ${styles.btnSmall}`} onClick={() => { setAddingStatic(true); setStaticDraft({ mac: "", ip: "", hostname: "", poolId: pools[0]?.id ?? "" }); }}>
              <PlusIcon /> {t("dhcp.addStaticManual")}
            </button>
          </div>
        </div>
        <div className={styles.card}>
          {addingStatic && (
            <div className={styles.filterBar} style={{ gap: 8, padding: "12px 16px", flexWrap: "wrap" }}>
              <input className={styles.input} style={{ maxWidth: 180 }} value={staticDraft.mac} onChange={e => setStaticDraft(d => ({ ...d, mac: e.target.value }))} placeholder={t("dhcp.staticMacPlaceholder")} data-invalid={staticDraft.mac !== "" && !validMac(staticDraft.mac)} />
              <input className={styles.input} style={{ maxWidth: 150 }} value={staticDraft.ip} onChange={e => setStaticDraft(d => ({ ...d, ip: e.target.value }))} placeholder={t("dhcp.staticIpPlaceholder")} data-invalid={staticDraft.ip !== "" && !validIp(staticDraft.ip)} />
              <input className={styles.input} style={{ maxWidth: 150 }} value={staticDraft.hostname} onChange={e => setStaticDraft(d => ({ ...d, hostname: e.target.value }))} placeholder={t("dhcp.staticHostnamePlaceholder")} />
              <select className={styles.filterSelect} value={staticDraft.poolId} onChange={e => setStaticDraft(d => ({ ...d, poolId: e.target.value }))}>
                <option value="">{t("dhcp.allPools")}</option>
                {pools.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
              </select>
              <button type="button" className={styles.btnPrimary} onClick={handleCreateStatic} disabled={!validMac(staticDraft.mac) || !validIp(staticDraft.ip)}>{t("dhcp.save")}</button>
              <button type="button" className={styles.btnSecondary} onClick={() => setAddingStatic(false)}>{t("dhcp.cancel")}</button>
            </div>
          )}
          {staticLeases.length === 0 && !addingStatic ? (
            <div className={styles.empty}>
              <div className={styles.emptyTitle}>{t("dhcp.noStaticTitle")}</div>
              <div className={styles.emptySub}>{t("dhcp.noStaticSub")}</div>
            </div>
          ) : staticLeases.length > 0 && (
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
                    editingStaticMac === l.mac ? (
                      <tr key={l.mac}>
                        <td className={styles.mono}>{l.mac}</td>
                        <td><input className={styles.input} style={{ width: 130 }} value={staticDraft.ip} onChange={e => setStaticDraft(d => ({ ...d, ip: e.target.value }))} data-invalid={staticDraft.ip !== "" && !validIp(staticDraft.ip)} /></td>
                        <td><input className={styles.input} style={{ width: 120 }} value={staticDraft.hostname} onChange={e => setStaticDraft(d => ({ ...d, hostname: e.target.value }))} /></td>
                        <td>
                          <select className={styles.filterSelect} value={staticDraft.poolId} onChange={e => setStaticDraft(d => ({ ...d, poolId: e.target.value }))}>
                            <option value="">{t("dhcp.allPools")}</option>
                            {pools.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
                          </select>
                        </td>
                        <td style={{ display: "flex", gap: 6 }}>
                          <button type="button" className={`${styles.btnPrimary} ${styles.btnSmall}`} onClick={handleUpdateStatic} disabled={!validIp(staticDraft.ip)}>{t("dhcp.save")}</button>
                          <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={() => setEditingStaticMac(null)}>{t("dhcp.cancel")}</button>
                        </td>
                      </tr>
                    ) : (
                      <tr key={l.mac}>
                        <td className={styles.mono}>{l.mac}</td>
                        <td className={styles.mono}>{l.ip}</td>
                        <td style={{ display: "flex", alignItems: "center", gap: 4 }}>
                          {l.hostname ?? ""}
                          <button type="button" className={styles.btnIcon} style={{ width: 24, height: 24, border: "none", background: "none", padding: 0 }} onClick={() => togglePin(l.mac, pinnedMap.get(l.mac) ?? false)} title={t(pinnedMap.get(l.mac) ? "dhcp.hostnamePinned" : "dhcp.hostnameNotPinned")}>
                            <PinIcon pinned={pinnedMap.get(l.mac) ?? false} />
                          </button>
                        </td>
                        <td>{poolNameMap.get(l.poolId) ?? l.poolId}</td>
                        <td style={{ display: "flex", gap: 6 }}>
                          <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={() => startEditStatic(l)} title={t("dhcp.editStatic")}>
                            {t("dhcp.editStatic")}
                          </button>
                          <button type="button" className={`${styles.btnIcon} ${styles.btnIconDanger}`} onClick={() => handleDeleteStatic(l.mac)} title={t("dhcp.deleteStatic")}>
                            <TrashIcon />
                          </button>
                        </td>
                      </tr>
                    )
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
          <div className={styles.sectionActions}>
            <label className={styles.toggleRow} style={{ fontSize: "0.8rem", gap: 4 }}>
              {t("dhcp.autoRefresh")}
              <Toggle checked={autoRefresh} onChange={setAutoRefresh} label={t("dhcp.autoRefresh")} />
            </label>
            <button type="button" className={`${styles.btnSecondary} ${styles.btnSmall}`} onClick={() => exportLeases()}>
              {t("dhcp.export")}
            </button>
          </div>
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
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("ip")}>{t("dhcp.leasesIp")}{sortArrow("ip")}</th>
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("mac")}>{t("dhcp.leasesMac")}{sortArrow("mac")}</th>
                    <th>Vendor</th>
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("hostname")}>{t("dhcp.leasesHostname")}{sortArrow("hostname")}</th>
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("poolId")}>{t("dhcp.pool")}{sortArrow("poolId")}</th>
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("grantedAt")}>{t("dhcp.leasesGranted")}{sortArrow("grantedAt")}</th>
                    <th style={{ cursor: "pointer" }} onClick={() => toggleSort("expiresAt")}>{t("dhcp.leasesExpires")}{sortArrow("expiresAt")}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {activeLeases.map(l => (
                    <tr key={l.mac} className={leaseRemainingPct(l) < 0.1 ? styles.leaseExpiring : undefined}>
                      <td className={styles.mono}>{l.ip}</td>
                      <td className={styles.mono}>{l.mac}</td>
                      <td style={{ opacity: 0.7, fontSize: "0.85em" }}>{macVendor(l.mac) ?? ""}</td>
                      <td>{l.hostname ?? ""}</td>
                      <td>{poolNameMap.get(l.poolId) ?? l.poolId}</td>
                      <td>{formatTs(l.grantedAt, locale)}</td>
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
              {["discover", "offer", "request", "ack", "nak", "release", "decline", "expired", "static_assign", "conflict"].map(et => (
                <option key={et} value={et}>{eventLabel(et)}</option>
              ))}
            </select>
            <label style={{ display: "flex", alignItems: "center", gap: 4, fontSize: "0.8rem" }}>
              {t("dhcp.eventFrom")}
              <input type="datetime-local" className={styles.input} style={{ width: 170 }} value={eventFrom} onChange={e => setEventFrom(e.target.value)} />
            </label>
            <label style={{ display: "flex", alignItems: "center", gap: 4, fontSize: "0.8rem" }}>
              {t("dhcp.eventTo")}
              <input type="datetime-local" className={styles.input} style={{ width: 170 }} value={eventTo} onChange={e => setEventTo(e.target.value)} />
            </label>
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
                        <td><span className={styles.evtBadge} data-type={ev.eventType}>{eventLabel(ev.eventType)}</span></td>
                        <td className={styles.mono}>{ev.mac}</td>
                        <td className={styles.mono}>{ev.ip}</td>
                        <td>{poolNameMap.get(ev.poolId) ?? ev.poolId}</td>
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

  const canSave = draft.name.trim() !== "" && validIp(draft.rangeStart) && validIp(draft.rangeEnd);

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
            <input className={styles.input} value={draft.rangeStart} onChange={e => set("rangeStart", e.target.value)} placeholder="192.168.1.100" data-invalid={draft.rangeStart !== "" && !validIp(draft.rangeStart)} />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.poolEnd")}</label>
            <input className={styles.input} value={draft.rangeEnd} onChange={e => set("rangeEnd", e.target.value)} placeholder="192.168.1.250" data-invalid={draft.rangeEnd !== "" && !validIp(draft.rangeEnd)} />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.subnetMask")}</label>
            <input className={styles.input} value={draft.subnetMask} onChange={e => set("subnetMask", e.target.value)} placeholder="255.255.255.0" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.gateway")}</label>
            <input className={styles.input} value={draft.gateway ?? ""} onChange={e => set("gateway", e.target.value || null)} placeholder="192.168.1.1" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.dnsServers")}</label>
            <input className={styles.input} value={draft.dnsServers.join(", ")} onChange={e => set("dnsServers", e.target.value.split(",").map(s => s.trim()).filter(Boolean))} placeholder="192.168.1.2" />
          </div>
          <div className={styles.field}>
            <label className={styles.label}>{t("dhcp.leaseDuration")}</label>
            <select className={styles.select} value={Math.round(draft.leaseDurationSecs / 3600)} onChange={e => set("leaseDurationSecs", Number(e.target.value) * 3600)}>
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
