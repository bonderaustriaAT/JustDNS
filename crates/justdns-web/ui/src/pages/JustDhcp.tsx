import { useCallback, useEffect, useState, type FormEvent } from "react";
import { api, apiErrorText, type DhcpView, type DhcpStaticLease } from "../lib/api";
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

export function JustDhcp() {
  const { t } = useI18n();
  const { settings } = useSettings();
  const enabled = settings.modules?.justDhcp?.enabled ?? false;

  const [view, setView] = useState<DhcpView | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  // Form state
  const [iface, setIface] = useState("");
  const [poolStart, setPoolStart] = useState("");
  const [poolEnd, setPoolEnd] = useState("");
  const [subnetMask, setSubnetMask] = useState("");
  const [gateway, setGateway] = useState("");
  const [dnsServers, setDnsServers] = useState("");
  const [domain, setDomain] = useState("");
  const [leaseDuration, setLeaseDuration] = useState(24);
  const [statics, setStatics] = useState<DhcpStaticLease[]>([]);

  // New static row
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

  return (
    <div className={styles.page}>
      <h2>{t("dhcp.title")}</h2>

      {error && <p className={styles.error}>{error}</p>}

      {view && (
        <p className={styles.usage}>
          {t("dhcp.poolUsage")
            .replace("{used}", String(view.poolUsed))
            .replace("{total}", String(view.poolTotal))}
        </p>
      )}

      <form onSubmit={save} className={styles.form}>
        <fieldset className={styles.fieldset}>
          <legend>{t("dhcp.pool")}</legend>
          <label>
            {t("dhcp.interface")}
            <input value={iface} onChange={(e) => setIface(e.target.value)} placeholder="eth0" />
          </label>
          <label>
            {t("dhcp.poolStart")}
            <input value={poolStart} onChange={(e) => setPoolStart(e.target.value)} placeholder="192.168.1.100" />
          </label>
          <label>
            {t("dhcp.poolEnd")}
            <input value={poolEnd} onChange={(e) => setPoolEnd(e.target.value)} placeholder="192.168.1.250" />
          </label>
          <label>
            {t("dhcp.subnetMask")}
            <input value={subnetMask} onChange={(e) => setSubnetMask(e.target.value)} placeholder="255.255.255.0" />
          </label>
          <label>
            {t("dhcp.gateway")}
            <input value={gateway} onChange={(e) => setGateway(e.target.value)} placeholder="192.168.1.1" />
          </label>
          <label>
            {t("dhcp.dnsServers")}
            <input value={dnsServers} onChange={(e) => setDnsServers(e.target.value)} placeholder="192.168.1.2, 8.8.8.8" />
          </label>
          <label>
            {t("dhcp.domain")}
            <input value={domain} onChange={(e) => setDomain(e.target.value)} placeholder="lan" />
          </label>
          <label>
            {t("dhcp.leaseDuration")}
            <input
              type="number"
              min={1}
              value={leaseDuration}
              onChange={(e) => setLeaseDuration(Number(e.target.value))}
            />
            <span className={styles.hint}>
              {t("dhcp.leaseDurationHours").replace("{h}", String(leaseDuration))}
            </span>
          </label>
        </fieldset>

        <fieldset className={styles.fieldset}>
          <legend>{t("dhcp.staticLeases")}</legend>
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
                  <td>{s.mac}</td>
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
                <td><input value={newMac} onChange={(e) => setNewMac(e.target.value)} placeholder="aa:bb:cc:dd:ee:ff" /></td>
                <td><input value={newIp} onChange={(e) => setNewIp(e.target.value)} placeholder="192.168.1.10" /></td>
                <td><input value={newHostname} onChange={(e) => setNewHostname(e.target.value)} placeholder="server" /></td>
                <td>
                  <button type="button" className={styles.addBtn} onClick={addStatic}>+</button>
                </td>
              </tr>
            </tbody>
          </table>
        </fieldset>

        <button type="submit" className={styles.saveBtn} disabled={saving}>
          {t("dhcp.save")}
        </button>
      </form>

      {view && view.leases.length > 0 && (
        <section className={styles.leaseSection}>
          <h3>{t("dhcp.leases")}</h3>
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
                  <td>{l.mac}</td>
                  <td>{l.ip}</td>
                  <td>{l.hostname ?? ""}</td>
                  <td>{formatExpiry(l.remainingSecs)}</td>
                  <td>{l.isStatic ? "✓" : ""}</td>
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
        </section>
      )}
    </div>
  );
}
