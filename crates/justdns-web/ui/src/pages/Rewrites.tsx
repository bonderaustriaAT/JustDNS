import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";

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
import { Toggle } from "../components/Toggle";
import { WriteGuard } from "../components/WriteGuard";
import { ApiError, api, type Alias, type CertLink, type CertOptions, type Rewrite, type RewritesView } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import styles from "./Rewrites.module.css";

/** Pick the message key for a mutation's failure, shown in the banner. A 409
 *  (an address object still in use) carries a precise server message, handled by
 *  the caller directly rather than through this map. */
function errorKey(error: unknown): MessageKey {
  if (error instanceof ApiError) {
    if (error.status === 400) return "rewrites.badInput";
    if (error.status === 404) return "common.notFound";
  }
  return "common.saveFailed";
}

/** Split a free-text field into separate tokens: entries are separated by commas
 *  or whitespace. Used for the IP fields and the name field, where several names
 *  can share one target. Empty fragments are dropped. */
function splitTokens(raw: string): string[] {
  return raw
    .split(/[\s,]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}

/** Translated sentence with its numbers set in bold (placeholders §0§, §1§). */
function rich(text: string, values: ReactNode[]): ReactNode[] {
  return text.split(/§(\d)§/).map((part, i) =>
    i % 2 === 1 ? <b key={i}>{values[Number(part)]}</b> : part,
  );
}

/** First provider, used when only one exists. */
function defaultProvider(options: CertOptions | null): string {
  return options?.providers[0]?.id ?? "";
}

const ARROW = (
  <svg className={styles.ic} viewBox="0 0 24 24">
    <path d="M4 12h15m-5-5 5 5-5 5" />
  </svg>
);

const ICON = {
  edit: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 20h4L19 9l-4-4L4 16v4z" />
      <path d="m13.5 6.5 4 4" />
    </svg>
  ),
  trash: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 7h16M10 11v6M14 11v6" />
      <path d="M6 7l1 13h10l1-13M9 7V4h6v3" />
    </svg>
  ),
  object: (
    <svg className={styles.ic} viewBox="0 0 24 24" aria-hidden="true">
      <rect x="4" y="4" width="16" height="16" rx="4" />
      <path d="M9 12h6M12 9v6" />
    </svg>
  ),
};

export function Rewrites() {
  const { t } = useI18n();
  const [view, setView] = useState<RewritesView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<Set<string>>(new Set());

  // The top rewrite form only ever adds; editing happens inline in the row.
  const [name, setName] = useState("");
  const [ips, setIps] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [certChoice, setCertChoice] = useState<CertChoice>("");
  const [certProvider, setCertProvider] = useState("");
  const { options: certOptions, reload: reloadCerts } = useCertOptions();
  const [editing, setEditing] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);

  // The address-object (alias) form and its own inline edit / confirm state.
  const [aliasName, setAliasName] = useState("");
  const [aliasIps, setAliasIps] = useState("");
  const [aliasEditing, setAliasEditing] = useState<string | null>(null);
  const [aliasConfirming, setAliasConfirming] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    api
      .rewrites(controller.signal)
      .then(setView)
      .catch(() => {
        if (controller.signal.aborted) return;
        setError(t("rewrites.loadFailed"));
      });
    return () => controller.abort();
  }, [t]);

  function mark(key: string, on: boolean) {
    setPending((prev) => {
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });
  }

  async function run(key: string, action: () => Promise<RewritesView>): Promise<boolean> {
    mark(key, true);
    setError(null);
    try {
      setView(await action());
      return true;
    } catch (err) {
      // A blocked delete (409) names the referencing rewrites in its message;
      // show that verbatim. Everything else maps to a translated line.
      setError(err instanceof ApiError && err.status === 409 ? err.message : t(errorKey(err)));
      return false;
    } finally {
      mark(key, false);
    }
  }

  function togglePicked(aliasName: string) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (next.has(aliasName)) next.delete(aliasName);
      else next.add(aliasName);
      return next;
    });
  }

  /** Resolve the certificate choice, then save; a created order is undone on failure. */
  async function saveLinked(
    key: string,
    names: string[],
    choice: CertChoice,
    provider: string,
    save: (cert: CertLink) => Promise<RewritesView>,
  ): Promise<boolean> {
    let resolved: Awaited<ReturnType<typeof resolveCertChoice>>;
    mark(key, true);
    setError(null);
    try {
      resolved = await resolveCertChoice(choice, names, provider || defaultProvider(certOptions));
    } catch (err) {
      setError(t("certLink.requestFailed", { error: requestError(err) }));
      return false;
    } finally {
      mark(key, false);
    }
    const ok = await run(key, () => save(resolved.link));
    if (!ok) await dropCreatedOrder(resolved.createdOrder);
    if (choice === "new") reloadCerts();
    return ok;
  }

  function submitAdd(event: FormEvent) {
    event.preventDefault();
    const addresses = splitTokens(ips);
    const aliases = [...picked];
    const names = splitTokens(name);
    if (names.length === 0) return;
    // A rewrite needs at least one target: an address or an object.
    if (addresses.length === 0 && aliases.length === 0) return;
    saveLinked("add", names, certChoice, certProvider, (cert) =>
      // No choice keeps the link of an existing name.
      api.setRewrites(names, addresses, aliases, cert.certId || cert.acmeOrderId ? cert : undefined),
    ).then((ok) => {
      if (ok) {
        setName("");
        setIps("");
        setPicked(new Set());
        setCertChoice("");
      }
    });
  }

  function saveEdit(
    original: string,
    newName: string,
    addresses: string[],
    aliases: string[],
    choice: CertChoice,
    provider: string,
  ) {
    saveLinked(`edit:${original}`, [newName], choice, provider, (cert) =>
      api.editRewrite(original, newName, addresses, aliases, cert),
    ).then((ok) => {
      if (ok) setEditing(null);
    });
  }

  function confirmRemove() {
    const target = confirming;
    if (!target) return;
    run(`rm:${target}`, () => api.removeRewrite(target)).then((ok) => {
      if (ok && editing === target) setEditing(null);
      setConfirming(null);
    });
  }

  function submitAliasAdd(event: FormEvent) {
    event.preventDefault();
    const addresses = splitTokens(aliasIps);
    const objectName = aliasName.trim();
    if (!objectName || addresses.length === 0) return;
    run("alias-add", () => api.setAlias(objectName, addresses)).then((ok) => {
      if (ok) {
        setAliasName("");
        setAliasIps("");
      }
    });
  }

  function saveAliasEdit(original: string, newName: string, addresses: string[]) {
    run(`alias-edit:${original}`, () => api.editAlias(original, newName, addresses)).then((ok) => {
      if (ok) setAliasEditing(null);
    });
  }

  function askRemoveAlias(alias: Alias) {
    // Catch an in-use object before any request, so the message can name the
    // referencing rewrites in the viewer's own language.
    const usedBy = (view?.rewrites ?? [])
      .filter((rewrite) => rewrite.aliases.includes(alias.name))
      .map((rewrite) => rewrite.name);
    if (usedBy.length > 0) {
      setError(t("aliases.inUse", { name: alias.name, names: usedBy.join(", ") }));
      return;
    }
    setError(null);
    setAliasConfirming(alias.name);
  }

  function confirmRemoveAlias() {
    const target = aliasConfirming;
    if (!target) return;
    run(`alias-rm:${target}`, () => api.removeAlias(target)).then((ok) => {
      if (ok && aliasEditing === target) setAliasEditing(null);
      setAliasConfirming(null);
    });
  }

  // Current address of each object, for the tooltip on a rewrite's alias chip.
  const aliasIpMap = useMemo(
    () => new Map((view?.aliases ?? []).map((alias) => [alias.name, alias.ips])),
    [view],
  );

  if (!view) {
    return (
      <div className={styles.page}>
        <header className={styles.head}>
          <div className={styles.headText}>
            <h1 className={styles.title}>{t("nav.rewrites")}</h1>
            <p className={styles.say}>{t("rewrites.lead")}</p>
          </div>
        </header>
        {error ? (
          <p className={styles.banner} role="alert">
            {error}
          </p>
        ) : (
          <div className={styles.card}>
            <div className={styles.skeleton} aria-hidden="true">
              <i />
              <i />
              <i />
            </div>
          </div>
        )}
      </div>
    );
  }

  const busy = pending.size > 0;
  const activeCount = view.rewrites.filter((rewrite) => rewrite.enabled).length;

  return (
    <div className={styles.page}>
      <header className={styles.head}>
        <div className={styles.headText}>
          <h1 className={styles.title}>
            {t("nav.rewrites")}
            <InfoHint label={t("nav.rewrites")} text={t("rewrites.hint")} />
          </h1>
          <p className={styles.say}>
            {view.rewrites.length > 0
              ? rich(t(view.rewrites.length === 1 ? "rewrites.sentenceOne" : "rewrites.sentence", {
                  n: "§0§",
                  on: "§1§",
                  objects: t(view.aliases.length === 1 ? "rewrites.objectsOne" : "rewrites.objects", { n: "§2§" }),
                }), [
                  view.rewrites.length,
                  activeCount,
                  view.aliases.length,
                ])
              : t("rewrites.lead")}
          </p>
        </div>
      </header>

      {error ? (
        <p className={styles.banner} role="alert">
          {error}
        </p>
      ) : null}

      <WriteGuard>
        <section className={styles.card} aria-label={t("nav.rewrites")}>
          <form className={styles.composer} onSubmit={submitAdd}>
            <h2 className={styles.composerTitle}>{t("rewrites.composerTitle")}</h2>
            <div className={styles.composerRow}>
              <input
                className={`${styles.inp} ${styles.mono}`}
                value={name}
                onChange={(event) => setName(event.target.value)}
                placeholder={t("rewrites.namePlaceholderAdd")}
                aria-label={t("rewrites.nameAriaAdd")}
                autoComplete="off"
                spellCheck={false}
              />
              <span className={styles.arrow} aria-hidden="true">
                {ARROW}
              </span>
              <input
                className={`${styles.inp} ${styles.mono}`}
                value={ips}
                onChange={(event) => setIps(event.target.value)}
                placeholder={t("rewrites.ipPlaceholder")}
                aria-label={t("rewrites.ipAria")}
                autoComplete="off"
                spellCheck={false}
              />
              <button
                type="submit"
                className={styles.btn}
                disabled={busy}
                data-busy={pending.has("add") || undefined}
              >
                {t("rewrites.save")}
              </button>
            </div>
            <AliasPicker
              available={view.aliases}
              selected={picked}
              onToggle={togglePicked}
              busy={busy}
            />
            <CertPicker
              options={certOptions}
              names={splitTokens(name)}
              value={certChoice}
              onChange={setCertChoice}
              providerId={certProvider || defaultProvider(certOptions)}
              onProvider={setCertProvider}
              busy={busy}
              showUnavailable
            />
            <p className={styles.hint}>
              {t("rewrites.multiHint")} {t("rewrites.targetHint")}
            </p>
          </form>

          {view.rewrites.length === 0 ? (
            <div className={styles.empty}>
              <svg className={styles.art} viewBox="0 0 120 60" aria-hidden="true">
                <rect x="8" y="20" width="40" height="20" rx="10" />
                <path d="M56 30h18m-6-6 6 6-6 6" />
                <rect x="82" y="18" width="30" height="24" rx="4" />
                <path d="M88 26h18M88 34h10" />
              </svg>
              <h3>{t("rewrites.emptyTitle")}</h3>
              <p>{t("rewrites.empty")}</p>
            </div>
          ) : (
            <>
              <div className={styles.thead} aria-hidden="true">
                <span />
                <span>{t("rewrites.colName")}</span>
                <span />
                <span>{t("rewrites.colTarget")}</span>
                <span />
              </div>
              <ul className={styles.rows}>
                {view.rewrites.map((rewrite) => (
                  <RewriteRow
                    key={rewrite.name}
                    rewrite={rewrite}
                    aliasIps={aliasIpMap}
                    available={view.aliases}
                    certOptions={certOptions}
                    editing={editing === rewrite.name}
                    busy={
                      pending.has(`edit:${rewrite.name}`) ||
                      pending.has(`en:${rewrite.name}`) ||
                      pending.has(`rm:${rewrite.name}`)
                    }
                    onStartEdit={() => {
                      setError(null);
                      setEditing(rewrite.name);
                    }}
                    onCancelEdit={() => setEditing(null)}
                    onSaveEdit={(newName, addresses, aliases, choice, provider) =>
                      saveEdit(rewrite.name, newName, addresses, aliases, choice, provider)
                    }
                    onToggle={(enabled) =>
                      run(`en:${rewrite.name}`, () => api.setRewriteEnabled(rewrite.name, enabled))
                    }
                    onRemove={() => setConfirming(rewrite.name)}
                  />
                ))}
              </ul>
            </>
          )}
        </section>

        <section className={styles.section} aria-labelledby="aliases-title">
          <div className={styles.sectionHead}>
            <h2 className={styles.sectionTitle} id="aliases-title">
              {t("aliases.title")}
              <InfoHint label={t("aliases.title")} text={t("aliases.hint")} />
            </h2>
            <p className={styles.sectionLead}>{t("aliases.lead")}</p>
          </div>

          <div className={styles.card}>
            <form className={styles.composer} data-quiet onSubmit={submitAliasAdd}>
              <div className={styles.composerRow}>
                <input
                  className={`${styles.inp} ${styles.mono}`}
                  value={aliasName}
                  onChange={(event) => setAliasName(event.target.value)}
                  placeholder={t("aliases.namePlaceholderAdd")}
                  aria-label={t("aliases.nameAriaAdd")}
                  autoComplete="off"
                  spellCheck={false}
                />
                <span className={styles.arrow} aria-hidden="true">
                  {ARROW}
                </span>
                <input
                  className={`${styles.inp} ${styles.mono}`}
                  value={aliasIps}
                  onChange={(event) => setAliasIps(event.target.value)}
                  placeholder={t("aliases.ipPlaceholder")}
                  aria-label={t("aliases.ipAria")}
                  autoComplete="off"
                  spellCheck={false}
                />
                <button
                  type="submit"
                  className={styles.btnGhost}
                  disabled={busy}
                  data-busy={pending.has("alias-add") || undefined}
                >
                  {t("aliases.add")}
                </button>
              </div>
              <p className={styles.hint}>{t("aliases.multiHint")}</p>
            </form>

            {view.aliases.length === 0 ? (
              <div className={styles.empty} data-size="sm">
                <p>{t("aliases.empty")}</p>
              </div>
            ) : (
              <ul className={styles.rows}>
                {view.aliases.map((alias) => (
                  <AliasRow
                    key={alias.name}
                    alias={alias}
                    usedBy={view.rewrites.filter((r) => r.aliases.includes(alias.name)).length}
                    editing={aliasEditing === alias.name}
                    busy={
                      pending.has(`alias-edit:${alias.name}`) ||
                      pending.has(`alias-rm:${alias.name}`)
                    }
                    onStartEdit={() => {
                      setError(null);
                      setAliasEditing(alias.name);
                    }}
                    onCancelEdit={() => setAliasEditing(null)}
                    onSaveEdit={(newName, addresses) =>
                      saveAliasEdit(alias.name, newName, addresses)
                    }
                    onRemove={() => askRemoveAlias(alias)}
                  />
                ))}
              </ul>
            )}
          </div>
        </section>
      </WriteGuard>

      {confirming ? (
        <ConfirmDialog
          title={t("rewrites.removeConfirmTitle")}
          body={t("rewrites.removeConfirmBody", { name: confirming })}
          confirmLabel={t("rewrites.removeConfirm")}
          cancelLabel={t("rewrites.cancel")}
          busy={pending.has(`rm:${confirming}`)}
          onConfirm={confirmRemove}
          onCancel={() => setConfirming(null)}
        />
      ) : null}

      {aliasConfirming ? (
        <ConfirmDialog
          title={t("aliases.removeConfirmTitle")}
          body={t("aliases.removeConfirmBody", { name: aliasConfirming })}
          confirmLabel={t("aliases.removeConfirm")}
          cancelLabel={t("aliases.cancel")}
          busy={pending.has(`alias-rm:${aliasConfirming}`)}
          onConfirm={confirmRemoveAlias}
          onCancel={() => setAliasConfirming(null)}
        />
      ) : null}
    </div>
  );
}

/** The toggle-chip picker for a rewrite's address objects. Clicking a chip adds
 *  or removes that object from the rewrite's targets. Shown both in the composer
 *  and in a row's inline editor. */
function AliasPicker({
  available,
  selected,
  onToggle,
  busy,
}: {
  available: Alias[];
  selected: Set<string>;
  onToggle: (name: string) => void;
  busy: boolean;
}) {
  const { t } = useI18n();
  return (
    <div className={styles.aliasPick}>
      <span className={styles.aliasPickLabel}>{t("rewrites.aliasesLabel")}</span>
      {available.length === 0 ? (
        <span className={styles.aliasPickEmpty}>{t("rewrites.aliasesNone")}</span>
      ) : (
        available.map((alias) => (
          <button
            key={alias.name}
            type="button"
            className={styles.chip}
            aria-pressed={selected.has(alias.name)}
            aria-label={t("rewrites.aliasToggleAria", { name: alias.name })}
            title={alias.ips.join(", ")}
            disabled={busy}
            onClick={() => onToggle(alias.name)}
          >
            {ICON.object}
            {alias.name}
          </button>
        ))
      )}
    </div>
  );
}

/** One rewrite. Normally a row with an on/off switch, the name, its targets as
 *  chips (addresses, then any address objects) and edit/remove controls. In edit
 *  mode the name, addresses and object picker turn into inputs right here. */
function RewriteRow({
  rewrite,
  aliasIps,
  available,
  certOptions,
  editing,
  busy,
  onStartEdit,
  onCancelEdit,
  onSaveEdit,
  onToggle,
  onRemove,
}: {
  rewrite: Rewrite;
  aliasIps: Map<string, string[]>;
  available: Alias[];
  certOptions: CertOptions | null;
  editing: boolean;
  busy: boolean;
  onStartEdit: () => void;
  onCancelEdit: () => void;
  onSaveEdit: (name: string, ips: string[], aliases: string[], cert: CertChoice, provider: string) => void;
  onToggle: (enabled: boolean) => void;
  onRemove: () => void;
}) {
  const { t } = useI18n();
  return (
    <li
      className={styles.row}
      data-editing={editing || undefined}
      data-off={!rewrite.enabled || undefined}
    >
      <div className={styles.rowSwitch}>
        <Toggle
          label={t(rewrite.enabled ? "rewrites.disableAria" : "rewrites.enableAria", {
            name: rewrite.name,
          })}
          checked={rewrite.enabled}
          disabled={busy || editing}
          onChange={onToggle}
        />
      </div>

      {editing ? (
        <RewriteEditor
          rewrite={rewrite}
          available={available}
          certOptions={certOptions}
          busy={busy}
          onSave={onSaveEdit}
          onCancel={onCancelEdit}
        />
      ) : (
        <>
          <span className={styles.name} title={rewrite.name}>
            {rewrite.name}
          </span>
          <span className={styles.arrow} aria-hidden="true">
            {ARROW}
          </span>
          <span className={styles.targets}>
            {rewrite.ips.map((ip) => (
              <span key={ip} className={styles.ip}>
                {ip}
              </span>
            ))}
            {rewrite.aliases.map((aliasName) => (
              <span
                key={aliasName}
                className={styles.objRef}
                title={t("rewrites.aliasChipTitle", {
                  ips: (aliasIps.get(aliasName) ?? []).join(", ") || aliasName,
                })}
              >
                {ICON.object}
                {aliasName}
              </span>
            ))}
            <CertBadge link={rewrite} options={certOptions} names={[rewrite.name]} />
          </span>
          <span className={styles.rowActions}>
            <button
              type="button"
              className={styles.iconBtn}
              aria-label={t("rewrites.editAria", { name: rewrite.name })}
              title={t("rewrites.editTitle")}
              disabled={busy}
              onClick={onStartEdit}
            >
              {ICON.edit}
            </button>
            <button
              type="button"
              className={styles.iconBtn}
              data-danger
              aria-label={t("rewrites.removeAria", { name: rewrite.name })}
              title={t("rewrites.removeTitle")}
              disabled={busy}
              onClick={onRemove}
            >
              {ICON.trash}
            </button>
          </span>
        </>
      )}
    </li>
  );
}

/** The inline editor for a rewrite: its name, addresses and object picker become
 *  inputs in place. Seeded from the rewrite on mount; reports the new name,
 *  addresses and selected objects on save. */
function RewriteEditor({
  rewrite,
  available,
  certOptions,
  busy,
  onSave,
  onCancel,
}: {
  rewrite: Rewrite;
  available: Alias[];
  busy: boolean;
  certOptions: CertOptions | null;
  onSave: (name: string, ips: string[], aliases: string[], cert: CertChoice, provider: string) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const [draftName, setDraftName] = useState(rewrite.name);
  const [draftIps, setDraftIps] = useState(rewrite.ips.join(", "));
  const [draftAliases, setDraftAliases] = useState<Set<string>>(new Set(rewrite.aliases));
  const [draftCert, setDraftCert] = useState<CertChoice>(linkToChoice(rewrite));
  const [draftProvider, setDraftProvider] = useState("");
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    nameRef.current?.focus();
    nameRef.current?.select();
  }, []);

  function toggle(name: string) {
    setDraftAliases((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    const addresses = splitTokens(draftIps);
    const aliases = [...draftAliases];
    const target = draftName.trim();
    if (!target) return;
    if (addresses.length === 0 && aliases.length === 0) return;
    onSave(target, addresses, aliases, draftCert, draftProvider);
  }

  return (
    <form className={styles.rowEdit} onSubmit={submit}>
      <div className={styles.composerRow}>
        <input
          ref={nameRef}
          className={`${styles.inp} ${styles.mono}`}
          value={draftName}
          onChange={(event) => setDraftName(event.target.value)}
          aria-label={t("rewrites.nameAriaEdit")}
          autoComplete="off"
          spellCheck={false}
        />
        <span className={styles.arrow} aria-hidden="true">
          {ARROW}
        </span>
        <input
          className={`${styles.inp} ${styles.mono}`}
          value={draftIps}
          onChange={(event) => setDraftIps(event.target.value)}
          aria-label={t("rewrites.ipAria")}
          autoComplete="off"
          spellCheck={false}
        />
      </div>
      <AliasPicker available={available} selected={draftAliases} onToggle={toggle} busy={busy} />
      <CertPicker
        options={certOptions}
        names={draftName.trim() ? [draftName.trim()] : []}
        value={draftCert}
        onChange={setDraftCert}
        providerId={draftProvider || defaultProvider(certOptions)}
        onProvider={setDraftProvider}
        busy={busy}
      />
      <div className={styles.editActions}>
        <button type="button" className={styles.btnGhost} data-size="sm" onClick={onCancel} disabled={busy}>
          {t("rewrites.cancel")}
        </button>
        <button
          type="submit"
          className={styles.btn}
          data-size="sm"
          disabled={busy}
          data-busy={busy || undefined}
        >
          {t("rewrites.update")}
        </button>
      </div>
    </form>
  );
}

/** One address object: a row with the name, its addresses as chips, how many
 *  rewrites use it, and edit/remove controls. Edit mode swaps in inputs. */
function AliasRow({
  alias,
  usedBy,
  editing,
  busy,
  onStartEdit,
  onCancelEdit,
  onSaveEdit,
  onRemove,
}: {
  alias: Alias;
  usedBy: number;
  editing: boolean;
  busy: boolean;
  onStartEdit: () => void;
  onCancelEdit: () => void;
  onSaveEdit: (name: string, ips: string[]) => void;
  onRemove: () => void;
}) {
  const { t } = useI18n();
  return (
    <li className={styles.row} data-kind="object" data-editing={editing || undefined}>
      <span className={styles.objGlyph} aria-hidden="true">
        {ICON.object}
      </span>
      {editing ? (
        <AliasEditor alias={alias} busy={busy} onSave={onSaveEdit} onCancel={onCancelEdit} />
      ) : (
        <>
          <span className={styles.nameBlock}>
            <span className={styles.name} title={alias.name}>
              {alias.name}
            </span>
            <span className={styles.usage}>
              {usedBy === 1
                ? t("aliases.usedByOne")
                : usedBy > 1
                  ? t("aliases.usedBy", { n: usedBy })
                  : t("aliases.unused")}
            </span>
          </span>
          <span className={styles.arrow} aria-hidden="true">
            {ARROW}
          </span>
          <span className={styles.targets}>
            {alias.ips.map((ip) => (
              <span key={ip} className={styles.ip}>
                {ip}
              </span>
            ))}
          </span>
          <span className={styles.rowActions}>
            <button
              type="button"
              className={styles.iconBtn}
              aria-label={t("aliases.editAria", { name: alias.name })}
              title={t("aliases.editTitle")}
              disabled={busy}
              onClick={onStartEdit}
            >
              {ICON.edit}
            </button>
            <button
              type="button"
              className={styles.iconBtn}
              data-danger
              aria-label={t("aliases.removeAria", { name: alias.name })}
              title={t("aliases.removeTitle")}
              disabled={busy}
              onClick={onRemove}
            >
              {ICON.trash}
            </button>
          </span>
        </>
      )}
    </li>
  );
}

/** The inline editor for an address object: name and addresses become inputs. */
function AliasEditor({
  alias,
  busy,
  onSave,
  onCancel,
}: {
  alias: Alias;
  busy: boolean;
  onSave: (name: string, ips: string[]) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const [draftName, setDraftName] = useState(alias.name);
  const [draftIps, setDraftIps] = useState(alias.ips.join(", "));
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    nameRef.current?.focus();
    nameRef.current?.select();
  }, []);

  function submit(event: FormEvent) {
    event.preventDefault();
    const addresses = splitTokens(draftIps);
    const target = draftName.trim();
    if (!target || addresses.length === 0) return;
    onSave(target, addresses);
  }

  return (
    <form className={styles.rowEdit} onSubmit={submit}>
      <div className={styles.composerRow}>
        <input
          ref={nameRef}
          className={`${styles.inp} ${styles.mono}`}
          value={draftName}
          onChange={(event) => setDraftName(event.target.value)}
          aria-label={t("aliases.nameAriaEdit")}
          autoComplete="off"
          spellCheck={false}
        />
        <span className={styles.arrow} aria-hidden="true">
          {ARROW}
        </span>
        <input
          className={`${styles.inp} ${styles.mono}`}
          value={draftIps}
          onChange={(event) => setDraftIps(event.target.value)}
          aria-label={t("aliases.ipAria")}
          autoComplete="off"
          spellCheck={false}
        />
      </div>
      <div className={styles.editActions}>
        <button type="button" className={styles.btnGhost} data-size="sm" onClick={onCancel} disabled={busy}>
          {t("aliases.cancel")}
        </button>
        <button
          type="submit"
          className={styles.btn}
          data-size="sm"
          disabled={busy}
          data-busy={busy || undefined}
        >
          {t("aliases.update")}
        </button>
      </div>
    </form>
  );
}
