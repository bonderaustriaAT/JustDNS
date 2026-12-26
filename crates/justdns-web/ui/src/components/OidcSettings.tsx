import { useState, useEffect, useCallback } from "react";
import { api, type OidcProviderAdmin } from "../lib/api";
import { useI18n } from "../lib/i18n";
import styles from "./OidcSettings.module.css";

const EMPTY_PROVIDER: OidcProviderAdmin = {
  id: "",
  displayName: "",
  issuerUrl: "",
  clientId: "",
  clientSecret: "",
  scopes: ["profile", "groups"],
  groupsClaim: "groups",
  roleMapping: null,
  autoCreateUsers: true,
  enabled: true,
};

export function OidcSettings() {
  const { t } = useI18n();
  const [providers, setProviders] = useState<OidcProviderAdmin[]>([]);
  const [editing, setEditing] = useState<OidcProviderAdmin | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(() => {
    api.oidcAdminProviders().then(setProviders).catch(() => {});
  }, []);

  useEffect(() => { reload(); }, [reload]);

  function startNew() {
    setEditing({ ...EMPTY_PROVIDER });
    setError(null);
  }

  function startEdit(p: OidcProviderAdmin) {
    setEditing({ ...p, clientSecret: "" });
    setError(null);
  }

  async function save() {
    if (!editing) return;
    if (!editing.id.trim() || !editing.issuerUrl.trim() || !editing.clientId.trim()) {
      setError(t("oidc.requiredFields"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const payload = { ...editing };
      if (!payload.clientSecret) {
        delete (payload as Record<string, unknown>).clientSecret;
      }
      await api.oidcAdminSet(payload);
      setEditing(null);
      reload();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  async function remove(id: string) {
    setBusy(true);
    try {
      await api.oidcAdminRemove(id);
      reload();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  return (
    <section className={styles.section}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("oidc.title")}</h3>
        <p className={styles.description}>{t("oidc.description")}</p>
      </div>

      {providers.length > 0 && (
        <div className={styles.list}>
          {providers.map((p) => (
            <div key={p.id} className={styles.row}>
              <div className={styles.rowInfo}>
                <span className={styles.name}>{p.displayName || p.id}</span>
                <span className={styles.url}>{p.issuerUrl}</span>
                <span className={styles.badge} data-on={p.enabled || undefined}>
                  {p.enabled ? t("oidc.active") : t("oidc.inactive")}
                </span>
              </div>
              <div className={styles.rowActions}>
                <button className={styles.smallBtn} onClick={() => startEdit(p)}>
                  {t("oidc.edit")}
                </button>
                <button className={`${styles.smallBtn} ${styles.danger}`} onClick={() => remove(p.id)}>
                  {t("oidc.remove")}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      {editing ? (
        <div className={styles.form}>
          {error && <p className={styles.error}>{error}</p>}
          <label className={styles.field}>
            <span>{t("oidc.providerId")}</span>
            <input
              value={editing.id}
              onChange={(e) => setEditing({ ...editing, id: e.target.value })}
              placeholder="keycloak-1"
              disabled={providers.some((p) => p.id === editing.id)}
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.displayName")}</span>
            <input
              value={editing.displayName}
              onChange={(e) => setEditing({ ...editing, displayName: e.target.value })}
              placeholder="Keycloak"
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.issuerUrl")}</span>
            <input
              value={editing.issuerUrl}
              onChange={(e) => setEditing({ ...editing, issuerUrl: e.target.value })}
              placeholder="https://keycloak.example.com/realms/myrealm"
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.clientId")}</span>
            <input
              value={editing.clientId}
              onChange={(e) => setEditing({ ...editing, clientId: e.target.value })}
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.clientSecret")}</span>
            <input
              type="password"
              value={editing.clientSecret ?? ""}
              onChange={(e) => setEditing({ ...editing, clientSecret: e.target.value })}
              placeholder={editing.hasSecret ? t("oidc.secretUnchanged") : ""}
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.scopes")}</span>
            <input
              value={editing.scopes.join(", ")}
              onChange={(e) =>
                setEditing({
                  ...editing,
                  scopes: e.target.value.split(",").map((s) => s.trim()).filter(Boolean),
                })
              }
              placeholder="profile, groups"
            />
          </label>
          <label className={styles.field}>
            <span>{t("oidc.groupsClaim")}</span>
            <input
              value={editing.groupsClaim}
              onChange={(e) => setEditing({ ...editing, groupsClaim: e.target.value })}
              placeholder="groups"
            />
          </label>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={editing.autoCreateUsers}
              onChange={(e) => setEditing({ ...editing, autoCreateUsers: e.target.checked })}
            />
            <span>{t("oidc.autoCreate")}</span>
          </label>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={editing.enabled}
              onChange={(e) => setEditing({ ...editing, enabled: e.target.checked })}
            />
            <span>{t("oidc.enabled")}</span>
          </label>
          <div className={styles.formActions}>
            <button className={styles.primary} onClick={save} disabled={busy}>
              {t("oidc.save")}
            </button>
            <button className={styles.smallBtn} onClick={() => setEditing(null)}>
              {t("oidc.cancel")}
            </button>
          </div>
        </div>
      ) : (
        <button className={styles.addBtn} onClick={startNew}>
          {t("oidc.addProvider")}
        </button>
      )}
    </section>
  );
}
