import { useEffect, useMemo, useRef, useState } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router-dom";

import {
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
import { Toggle } from "../components/Toggle";
import { api, apiErrorText, type HomePortal, type HomeView, type LocalCaView } from "../lib/api";
import {
  cleanLabel,
  designerUrl,
  HOME_LIMITS,
  hostLabel,
  noteHomeAvailable,
  PORTAL_DOMAIN,
  portalUrl,
  toWire,
  useJustHomeAvailable,
  useUserList,
  validatePortal,
} from "../lib/home";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { UI } from "./HomeIcon";
import { AccessChoice, CopyButton, UserPicker } from "./JustHome";
import styles from "./JustHome.module.css";

/** Name, address and access of one portal. Tiles are arranged in the designer. */
export function JustHomeSettings() {
  const { id = "" } = useParams();
  const { t } = useI18n();
  const navigate = useNavigate();
  const { isAdmin, isPrimary } = useAuth();
  const canWrite = isAdmin && isPrimary;
  const known = useJustHomeAvailable();
  const userList = useUserList(canWrite);

  const [view, setView] = useState<HomeView | null>(null);
  const [draft, setDraft] = useState<HomePortal | null>(null);
  const [saved, setSaved] = useState("");
  const [notFound, setNotFound] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [showProblems, setShowProblems] = useState(false);
  const [confirm, setConfirm] = useState<"delete" | null>(null);
  const [busy, setBusy] = useState(false);
  const [localCa, setLocalCa] = useState<LocalCaView | null>(null);
  const { options: certOptions } = useCertOptions();
  const [certChoice, setCertChoice] = useState<CertChoice | null>(null);
  const [certProvider, setCertProvider] = useState<string | undefined>();
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    const controller = new AbortController();
    setNotFound(false);
    api
      .home(controller.signal)
      .then((next) => {
        noteHomeAvailable(next.available);
        setView(next);
        const portal = next.portals.find((item) => item.id === id);
        if (!portal) {
          setNotFound(true);
          return;
        }
        const loaded = { ...portal, localTls: portal.localTls === true };
        setDraft(loaded);
        setSaved(JSON.stringify(loaded));
        setLoadError(null);
      })
      .catch(() => {
        if (!controller.signal.aborted) setLoadError(tRef.current("home.loadFailed"));
      });
    return () => controller.abort();
  }, [id]);

  // Sync cert choice when portal or cert options load.
  useEffect(() => {
    if (draft && certOptions) {
      setCertChoice(linkToChoice(draft));
    }
  }, [draft?.id, certOptions]); // eslint-disable-line react-hooks/exhaustive-deps

  // CA state: once on load and after each save (leaf issued then).
  useEffect(() => {
    const controller = new AbortController();
    api
      .localCa(controller.signal)
      .then(setLocalCa)
      .catch(() => {
        if (!controller.signal.aborted) setLocalCa(null);
      });
    return () => controller.abort();
  }, [id, saved]);

  const dirty = draft !== null && JSON.stringify(draft) !== saved;
  const problems = useMemo(() => (draft ? validatePortal(draft).portal : {}), [draft]);
  const shown = showProblems ? problems : {};

  if (known === false || view?.available === false) return <Navigate to="/" replace />;

  const crumb = (
    <Link to="/justhome" className={styles.crumb}>
      {UI.back}
      {t("home.title")}
    </Link>
  );

  if (notFound || (loadError && !draft)) {
    return (
      <div className={styles.page}>
        {crumb}
        <p className={styles.banner} role="alert">
          {notFound ? t("home.notFound") : loadError}
        </p>
      </div>
    );
  }
  if (!draft || !view) {
    return (
      <div className={styles.page}>
        {crumb}
        <p className={styles.muted}>{t("common.loading")}</p>
      </div>
    );
  }

  const portal = draft;
  const savedPortal = saved !== "" ? (JSON.parse(saved) as HomePortal) : null;
  const savedTls = savedPortal?.localTls === true;
  const savedDomain = savedPortal?.customDomain;
  const address = savedDomain
    ? portalUrl(savedDomain, true)
    : portalUrl(portal.host, savedTls);
  const leaf = localCa?.leaves.find((item) => item.host === portal.host);
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
  const conflict = view.hostConflicts.includes(portal.host);

  function change(patch: Partial<HomePortal>) {
    setMessage(null);
    setDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  }

  async function save() {
    if (Object.keys(problems).length > 0) {
      setShowProblems(true);
      setMessage({ ok: false, text: t("home.err.fix") });
      return;
    }
    setSaving(true);
    setMessage(null);
    let wire = toWire({ ...portal, name: portal.name.trim() });
    let createdOrder: string | null = null;
    if (portal.customDomain && certChoice && certChoice !== "") {
      try {
        const resolved = await resolveCertChoice(
          certChoice,
          [portal.customDomain],
          certProvider || certOptions?.providers[0]?.id || "",
        );
        createdOrder = resolved.createdOrder;
        wire = { ...wire, certId: resolved.link.certId, acmeOrderId: resolved.link.acmeOrderId };
      } catch (err) {
        setMessage({ ok: false, text: requestError(err) });
        setSaving(false);
        return;
      }
    } else if (!portal.customDomain) {
      wire = { ...wire, certId: undefined, acmeOrderId: undefined };
    }
    try {
      const sent = await api.updateHomePortal(wire);
      const result = { ...sent, localTls: sent.localTls === true };
      setDraft(result);
      setSaved(JSON.stringify(result));
      setCertChoice(linkToChoice(result));
      setShowProblems(false);
      setMessage({ ok: true, text: t("home.saved") });
    } catch (err) {
      if (createdOrder) dropCreatedOrder(createdOrder);
      setMessage({ ok: false, text: apiErrorText(err) ?? t("common.saveFailed") });
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    setBusy(true);
    try {
      await api.deleteHomePortal(portal.id);
      setSaved("");
      navigate("/justhome");
    } catch (err) {
      setMessage({ ok: false, text: apiErrorText(err) ?? t("common.saveFailed") });
      setConfirm(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <div className={styles.headerText}>
          {crumb}
          <h1 className={styles.title}>{portal.name.trim() || t("home.portal.unnamed")}</h1>
          <div className={styles.addressLine}>
            <a className={styles.hostLink} href={address} target="_blank" rel="noreferrer noopener">
              <span className={styles.hostText}>{portal.host}</span>
              {UI.external}
            </a>
            <CopyButton value={address} label={t("home.copy")} />
          </div>
        </div>
        {canWrite ? (
          <div className={styles.headerActions}>
            <a className={styles.ghostButton} href={designerUrl(portal.id)}>
              {UI.layout}
              {t("home.design")}
            </a>
            <button
              type="button"
              className={styles.primaryButton}
              disabled={!dirty || saving}
              onClick={() => void save()}
            >
              {saving ? t("home.saving") : t("home.save")}
            </button>
          </div>
        ) : null}
      </header>

      {!canWrite ? (
        <p className={styles.readOnly}>{isAdmin ? t("home.followerOnly") : t("home.adminOnly")}</p>
      ) : null}
      {conflict ? (
        <p className={styles.conflict} role="status">
          {UI.warn}
          <span>{t("home.conflict")}</span>
        </p>
      ) : null}
      {message ? (
        <p className={message.ok ? styles.okBanner : styles.banner} role="alert">
          {message.text}
        </p>
      ) : null}

      <fieldset className={styles.settingsCard} disabled={!canWrite}>
        <label className={styles.formField}>
          <span className={styles.fieldLabel}>{t("home.portal.name")}</span>
          <input
            className={styles.input}
            value={portal.name}
            maxLength={HOME_LIMITS.title}
            aria-invalid={shown.name ? true : undefined}
            data-invalid={shown.name ? true : undefined}
            onChange={(e) => change({ name: e.target.value })}
          />
          {shown.name ? <span className={styles.fieldError}>{t(shown.name)}</span> : null}
        </label>
        <div className={styles.formField}>
          <span className={styles.fieldLabel}>
            {t("home.portal.address")}
            <InfoHint label={t("home.portal.address")} text={t("home.reach.hint")} />
          </span>
          <div className={styles.addressBox} data-size="sm" data-invalid={shown.host ? true : undefined}>
            <label className={styles.addressEdit}>
              <input
                className={styles.addressInput}
                value={hostLabel(portal.host)}
                maxLength={63}
                spellCheck={false}
                autoCapitalize="off"
                aria-label={t("home.portal.address")}
                aria-invalid={shown.host ? true : undefined}
                onChange={(e) => change({ host: cleanLabel(e.target.value) + PORTAL_DOMAIN })}
                onBlur={() =>
                  change({ host: hostLabel(portal.host).replace(/^-+|-+$/g, "") + PORTAL_DOMAIN })
                }
              />
              <span className={styles.addressSuffix} aria-hidden="true">
                {PORTAL_DOMAIN}
              </span>
            </label>
          </div>
          {shown.host ? (
            <span className={styles.fieldError}>{t(shown.host)}</span>
          ) : (
            <span className={styles.fieldHint}>{t("home.portal.addressHint")}</span>
          )}
        </div>
        <div className={styles.formField}>
          <span className={styles.fieldLabel} id={`${portal.id}-who`}>
            {t("home.create.who")}
          </span>
          <AccessChoice
            labelledBy={`${portal.id}-who`}
            value={portal.access}
            disabled={!canWrite}
            compact
            onChange={(access) => change({ access })}
          />
        </div>
        {localCa?.available || portal.localTls ? (
          <div className={styles.formField}>
            <span className={styles.tlsRow}>
              <span className={styles.fieldLabel}>
                {t("home.tls.toggle")}
                <InfoHint label={t("home.tls.toggle")} text={t("home.tls.info")} />
              </span>
              <Toggle
                checked={portal.localTls === true}
                onChange={(localTls) => change({ localTls, customDomain: undefined, certId: undefined, acmeOrderId: undefined })}
                label={t("home.tls.toggle")}
                disabled={!canWrite || !!portal.customDomain}
                describedBy={`${portal.id}-tls-hint`}
              />
            </span>
            <span className={styles.fieldHint} id={`${portal.id}-tls-hint`}>
              {!portal.localTls
                ? t("home.tls.off")
                : localCa?.broken
                  ? t("home.tls.broken")
                  : !savedTls
                    ? t("home.tls.pending")
                    : leaf
                      ? t("home.tls.active", { date: date.format(new Date(leaf.notAfterMs)) })
                      : t("home.tls.noLeaf")}
            </span>
            {portal.localTls && localCa?.ca ? (
              <span className={styles.tlsActions}>
                <a className={styles.ghostButton} data-compact href="/api/justport/local-ca/justdns-ca.crt" download>
                  {t("certs.downloadCaCrt")}
                </a>
                <a className={styles.ghostButton} data-compact href="/api/justport/local-ca/justdns-ca.pem" download>
                  {t("certs.downloadCaPem")}
                </a>
                <span className={styles.fieldHint}>{t("home.tls.trust")}</span>
              </span>
            ) : null}
          </div>
        ) : null}
        {!portal.localTls ? (
          <div className={styles.formField}>
            <span className={styles.fieldLabel}>
              {t("home.customDomain.label")}
              <InfoHint label={t("home.customDomain.label")} text={t("home.customDomain.info")} />
            </span>
            <input
              type="text"
              className={styles.input}
              value={portal.customDomain ?? ""}
              placeholder="portal.example.com"
              disabled={!canWrite}
              onChange={(e) => {
                const v = e.target.value.trim();
                change({ customDomain: v || undefined });
              }}
            />
            {portal.customDomain && isPublicName(portal.customDomain) ? (
              <CertPicker
                options={certOptions}
                names={[portal.customDomain]}
                value={certChoice ?? ""}
                onChange={(choice) => setCertChoice(choice)}
                providerId={certProvider ?? ""}
                onProvider={setCertProvider}
                busy={saving}
              />
            ) : portal.customDomain ? (
              <span className={styles.fieldHint}>{t("home.customDomain.invalid")}</span>
            ) : (
              <span className={styles.fieldHint}>{t("home.customDomain.hint")}</span>
            )}
          </div>
        ) : null}
        {portal.access === "login" ? (
          <UserPicker
            users={portal.users}
            list={canWrite ? userList : "unavailable"}
            disabled={!canWrite}
            onChange={(users) => change({ users })}
          />
        ) : null}
        {canWrite ? (
          <button type="button" className={styles.dangerButton} onClick={() => setConfirm("delete")}>
            {UI.trash}
            {t("home.delete.action")}
          </button>
        ) : null}
      </fieldset>

      {confirm ? (
        <ConfirmDialog
          title={t("home.delete.title")}
          body={t("home.delete.body", { name: portal.name, host: portal.host })}
          confirmLabel={t("home.delete.confirm")}
          cancelLabel={t("home.cancel")}
          busy={busy}
          onConfirm={() => void remove()}
          onCancel={() => setConfirm(null)}
        />
      ) : null}
    </div>
  );
}
