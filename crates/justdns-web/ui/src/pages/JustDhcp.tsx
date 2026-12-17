import { useCallback, useEffect, useState, type FormEvent } from "react";
import { api, apiErrorText, type DhcpView, type DhcpStaticLease } from "../lib/api";
import { ICONS } from "../lib/icons";
import { useI18n } from "../lib/i18n";
import { useSettings } from "../state/settings";
import styles from "./JustDhcp.module.css";

function formatExpiry(secs: number): string {
  if (secs >= 1e15) return "∞";
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

const LEASE_HOURS = [1, 2, 4, 8, 12, 24, 48, 168];

export function JustDhcp() {
  const { t } = useI18n();
  const { settings } = useSettings();
  const enabled = settings.modules?.justDhcp?.enabled ?? false;

  const [view, setView] = useState<DhcpView | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  const [iface, setIface] = useState("");
  const [poolStart, setPoolStart] = useState("");
  const [poolEnd, setPoolEnd] = useState("");
  const [subnetMask, setSubnetMask] = useState("");
  const [gateway, setGateway] = useState("");
  const [dnsServers, setDnsServers] = useState("");
  const [domain, setDomain] = useState("");
  const [leaseDuration, setLeaseDuration] = useState(24);
  const [statics, setStatics] = useState<DhcpStaticLease[]>([]);

  const [newMac, setNewMac] = useState("");
  const [newIp, setNewIp] = useState("");
  const [newHostname, setNewHostname] = useState("");

  const load = useCallback(async () => {
    try {
      const data = await api.justDhcp();
      setView(data);
      setIface(data.config.interface);
      setPoolStart(data.config.poolStart);
      setPoolEnd(data.config.poolEnd);
      setSubnetMask(data.config.subnetMask);
      setGateway(data.config.gateway);
      setDnsServers(data.config.dnsServers.join(", "));
      setDomain(data.config.domain ?? "");
      setLeaseDuration(Math.round(data.config.leaseDurationSecs / 3600));
      setStatics(data.config.staticLeases);
    } catch (e) {
      setError(apiErrorText(e) ?? "");
    }
  }, []);

  useEffect(() => { load(); }, [load]);

  if (!enabled) {
    return <div className={styles.page}><p className={styles.off}>{t("dhcp.off")}</p></div>;
  }

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setError("");
    try {
      const data = await api.updateDhcpConfig({
        interface: iface,
        poolStart,
        poolEnd,
        subnetMask,
        gateway,
        dnsServers: dnsServers.split(",").map((s) => s.trim()).filter(Boolean),
        domain: domain || undefined,
        leaseDurationSecs: leaseDuration * 3600,
        staticLeases: statics,
      });
      setView(data);
    } catch (e) {
      setError(apiErrorText(e) ?? "");
    } finally {
      setSaving(false);
    }
  };

  const addStatic = () => {
    if (!newMac || !newIp) return;
    setStatics([...statics, { mac: newMac, ip: newIp, hostname: newHostname || null }]);
    setNewMac("");
    setNewIp("");
    setNewHostname("");
  };

  const removeStatic = (i: number) => {
    setStatics(statics.filter((_, idx) => idx !== i));
  };

  const deleteLease = async (mac: string) => {
    try {
      await api.deleteDhcpLease(mac);
      load();
    } catch (e) {
      setError(apiErrorText(e) ?? "");
    }
  };

  const poolPct = view && view.poolTotal > 0
    ? Math.round((view.poolUsed / view.poolTotal) * 100)
    : 0;

  const leaseDurLabel = (h: number) => {
    if (h < 24) return `${h} ${t("dhcp.hours")}`;
    if (h === 24) return `1 ${t("dhcp.day")}`;
    if (h === 48) return `2 ${t("dhcp.days")}`;
    return `7 ${t("dhcp.days")}`;
  };

  return (
    <div className={styles.page}>
      <div className={styles.header}>
        <span className={styles.headerIcon}>{ICONS.justdhcp}</span>
        <h2 className={styles.headerTitle}>{t("dhcp.title")}</h2>
        <span className={styles.betaBadge}>Beta</span>
      </div>

      {error && <p className={styles.error}>{error}</p>}

      {view && (
        <div className={styles.statusRow}>
          <div className={styles.stat}>
            <div className={styles.statLabel}>{t("dhcp.poolUsageLabel")}</div>
            <div className={`${styles.statVal} ${styles.statAccent}`}>
              {view.poolUsed} / {view.poolTotal}
            </div>
            <div className={styles.poolBar}>
              <div className={styles.poolFill} style={{ width: `${poolPct}%` }} />
            </div>
          </div>
          <div className={styles.stat}>
            <div className={styles.statLabel}>{t("dhcp.leases")}</div>
            <div className={styles.statVal}>{view.leases.length}</div>
          </div>
          <div className={styles.stat}>
            <div className={styles.statLabel}>{t("dhcp.staticLeases")}</div>
            <div className={styles.statVal}>{statics.length}</div>
          </div>
          <div className={styles.stat}>
            <div className={styles.statLabel}>Server</div>
            <div className={`${styles.statVal} ${view.enabled ? styles.statSuccess : ""}`}>
              {view.enabled ? t("dhcp.serverActive") : t("dhcp.serverInactive")}
            </div>
          </div>
        </div>
      )}

      <form onSubmit={save}>
        <div className={styles.card}>
          <div className={styles.cardTitle}>{t("dhcp.pool")}</div>
          <div className={styles.fieldGrid}>
            <div className={`${styles.field} ${styles.fieldFull}`}>
              <label>
                {t("dhcp.interface")}
                {iface && <span className={styles.autoBadge}>{t("dhcp.autoDetected")}</span>}
              </label>
              <input value={iface} onChange={(e) => setIface(e.target.value)} placeholder="eth0" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.poolStart")}</label>
              <input value={poolStart} onChange={(e) => setPoolStart(e.target.value)} placeholder="192.168.1.100" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.poolEnd")}</label>
              <input value={poolEnd} onChange={(e) => setPoolEnd(e.target.value)} placeholder="192.168.1.250" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.subnetMask")}</label>
              <input value={subnetMask} onChange={(e) => setSubnetMask(e.target.value)} placeholder="255.255.255.0" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.gateway")}</label>
              <input value={gateway} onChange={(e) => setGateway(e.target.value)} placeholder="192.168.1.1" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.dnsServers")}</label>
              <input value={dnsServers} onChange={(e) => setDnsServers(e.target.value)} placeholder="192.168.1.2" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.domain")}</label>
              <input value={domain} onChange={(e) => setDomain(e.target.value)} placeholder="lan" />
            </div>
            <div className={styles.field}>
              <label>{t("dhcp.leaseDuration")}</label>
              <select value={leaseDuration} onChange={(e) => setLeaseDuration(Number(e.target.value))}>
                {LEASE_HOURS.map((h) => (
                  <option key={h} value={h}>{leaseDurLabel(h)}</option>
                ))}
              </select>
            </div>
          </div>
        </div>

        <div className={styles.card}>
          <div className={styles.cardTitle}>{t("dhcp.staticLeases")}</div>
          <table className={styles.table}>
            <thead>
              <tr>
                <th>{t("dhcp.staticMac")}</th>
                <th>{t("dhcp.staticIp")}</th>
                <th>{t("dhcp.staticHostname")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {statics.map((s, i) => (
                <tr key={i}>
                  <td className={styles.mac}>{s.mac}</td>
                  <td>{s.ip}</td>
                  <td>{s.hostname ?? ""}</td>
                  <td>
                    <button type="button" className={styles.removeBtn} onClick={() => removeStatic(i)}>
                      &times;
                    </button>
                  </td>
                </tr>
              ))}
              <tr>
                <td><input className={styles.mac} value={newMac} onChange={(e) => setNewMac(e.target.value)} placeholder="aa:bb:cc:dd:ee:ff" /></td>
                <td><input value={newIp} onChange={(e) => setNewIp(e.target.value)} placeholder="192.168.1.10" /></td>
                <td><input value={newHostname} onChange={(e) => setNewHostname(e.target.value)} placeholder="server" /></td>
                <td>
                  <button type="button" className={styles.addBtn} onClick={addStatic}>+</button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        {view && view.leases.length > 0 && (
          <div className={styles.card}>
            <div className={styles.cardTitle}>{t("dhcp.leases")}</div>
            <table className={styles.table}>
              <thead>
                <tr>
                  <th>{t("dhcp.leasesMac")}</th>
                  <th>{t("dhcp.leasesIp")}</th>
                  <th>{t("dhcp.leasesHostname")}</th>
                  <th>{t("dhcp.leasesExpires")}</th>
                  <th>{t("dhcp.leasesStatic")}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {view.leases.map((l) => (
                  <tr key={l.mac}>
                    <td className={styles.mac}>{l.mac}</td>
                    <td>{l.ip}</td>
                    <td>{l.hostname ?? ""}</td>
                    <td>{l.isStatic ? "–" : formatExpiry(l.remainingSecs)}</td>
                    <td>
                      <span className={`${styles.badge} ${l.isStatic ? styles.badgeStatic : styles.badgeDynamic}`}>
                        {l.isStatic ? t("dhcp.static") : t("dhcp.dynamic")}
                      </span>
                    </td>
                    <td>
                      {!l.isStatic && (
                        <button
                          type="button"
                          className={styles.removeBtn}
                          onClick={() => deleteLease(l.mac)}
                          title={t("dhcp.leasesDelete")}
                        >
                          &times;
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        <div className={styles.btnRow}>
          <button type="submit" className={styles.saveBtn} disabled={saving}>
            {t("dhcp.save")}
          </button>
          <button type="button" className={styles.discardBtn} onClick={load}>
            {t("dhcp.discard")}
          </button>
        </div>
      </form>
    </div>
  );
}
