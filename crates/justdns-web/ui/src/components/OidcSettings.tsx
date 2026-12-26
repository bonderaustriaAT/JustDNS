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

function ShieldIcon() {
  return (
    <svg viewBox="0 0 24 24">
      <path d="M12 2l7 4v5c0 5.25-3.5 9.74-7 11-3.5-1.26-7-5.75-7-11V6l7-4z" />
    </svg>
  );
}

function PlusIcon() {
  return (
    <svg viewBox="0 0 24 24">
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </svg>
  );
}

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

  const isNewProvider = editing ? !providers.some((p) => p.id === editing.id) : false;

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
                <span className={styles.providerIcon}><ShieldIcon /></span>
                <div className={styles.nameBlock}>
                  <span className={styles.name}>{p.displayName || p.id}</span>
                  <span className={styles.url}>{p.issuerUrl}</span>
                </div>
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
          <div className={styles.formHeader}>
            {isNewProvider ? t("oidc.addProvider") : t("oidc.editProvider")}
          </div>

          {error && <p className={styles.error}>{error}</p>}

          <div className={styles.formBody}>
            <div className={styles.fieldGroup}>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("oidc.providerId")}</span>
                <input
                  type="text"
                  value={editing.id}
                  onChange={(e) => setEditing({ ...editing, id: e.target.value })}
                  placeholder="keycloak-1"
                  disabled={!isNewProvider}
                />
              </label>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("oidc.displayName")}</span>
                <input
                  type="text"
                  value={editing.displayName}
                  onChange={(e) => setEditing({ ...editing, displayName: e.target.value })}
                  placeholder="Keycloak"
                />
              </label>
            </div>

            <label className={styles.field}>
              <span className={styles.fieldLabel}>{t("oidc.issuerUrl")}</span>
              <input
                type="url"
                value={editing.issuerUrl}
                onChange={(e) => setEditing({ ...editing, issuerUrl: e.target.value })}
                placeholder="https://keycloak.example.com/realms/myrealm"
              />
            </label>

            <div className={styles.fieldGroup}>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("oidc.clientId")}</span>
                <input
                  type="text"
                  value={editing.clientId}
                  onChange={(e) => setEditing({ ...editing, clientId: e.target.value })}
                />
              </label>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("oidc.clientSecret")}</span>
                <input
                  type="password"
                  value={editing.clientSecret ?? ""}
                  onChange={(e) => setEditing({ ...editing, clientSecret: e.target.value })}
                  placeholder={editing.hasSecret ? t("oidc.secretUnchanged") : ""}
                />
              </label>
            </div>

            <div className={styles.fieldGroup}>
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("oidc.scopes")}</span>
                <input
                  type="text"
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
                <span className={styles.fieldLabel}>{t("oidc.groupsClaim")}</span>
                <input
                  type="text"
                  value={editing.groupsClaim}
                  onChange={(e) => setEditing({ ...editing, groupsClaim: e.target.value })}
                  placeholder="groups"
                />
              </label>
            </div>

            <label className={styles.checkRow}>
              <input
                type="checkbox"
                checked={editing.autoCreateUsers}
                onChange={(e) => setEditing({ ...editing, autoCreateUsers: e.target.checked })}
              />
              <span>{t("oidc.autoCreate")}</span>
            </label>
            <label className={styles.checkRow}>
              <input
                type="checkbox"
                checked={editing.enabled}
                onChange={(e) => setEditing({ ...editing, enabled: e.target.checked })}
              />
              <span>{t("oidc.enabled")}</span>
            </label>
          </div>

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
          <PlusIcon />
          {t("oidc.addProvider")}
        </button>
      )}
    </section>
  );
}
