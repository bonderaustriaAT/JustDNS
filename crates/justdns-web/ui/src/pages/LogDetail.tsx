import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "react-router-dom";

import { api, type ClassifyResult, type CustomListView, type QueryTrace, type TraceStep } from "../lib/api";
import { RECURSIVE_RESOLVER, blockListLabel, resolverLabel, transportLabel } from "../lib/dns";
import { countryName, describeGeo } from "../lib/geo";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { OUTCOME_KEY, STAGE_KEY, STAGE_LINK } from "../lib/trace";
import type { LogRow } from "../lib/useLogs";
import { useAuth } from "../state/auth";
import { ClientName } from "./ClientName";
import { DecisionMark, Icon } from "./Logs";
import styles from "./Logs.module.css";

type Station = {
  key: string;
  label: string;
  value: ReactNode;
  state: "pass" | "stop" | "warn" | "info" | "end";
  link?: { to: string; label: string };
};

/** The trace for one entry, read from the durable log on demand.
 *  undefined while loading, null when none is stored. */
function useTrace(row: LogRow) {
  const [trace, setTrace] = useState<QueryTrace | null | undefined>(undefined);
  useEffect(() => {
    const controller = new AbortController();
    api
      .queryTrace(
        { at_ms: row.at_ms, client: row.client, name: row.rawName, record_type: row.recordTypeNum },
        controller.signal,
      )
      .then((result) => setTrace(result))
      .catch(() => setTrace(null));
    return () => controller.abort();
  }, [row.at_ms, row.client, row.rawName, row.recordTypeNum]);
  return trace;
}

/** Which list blocked the name and by which rule. Only fetched for blocks. */
function useClassify(name: string, enabled: boolean) {
  const [result, setResult] = useState<ClassifyResult | null | undefined>(undefined);
  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    api
      .classify(name, controller.signal)
      .then((r) => setResult(r))
      .catch(() => setResult(null));
    return () => controller.abort();
  }, [name, enabled]);
  return result;
}

/** Plain IPv4 or IPv6 address, the only client the device allow accepts. */
function isAddress(value: string): boolean {
  return /^\d{1,3}(\.\d{1,3}){3}$/.test(value) || (value.includes(":") && /^[0-9a-fA-F:.]+$/.test(value));
}

function phishingKind(row: LogRow, t: (key: MessageKey) => string): string {
  if (!row.phishing) return "";
  const kind =
    row.phishing.kind === "lookalike"
      ? t("phishing.kindLookalike")
      : row.phishing.kind === "punycode"
        ? t("phishing.kindPunycode")
        : t("phishing.kindNrd");
  return row.phishing.brand ? `${kind} · ${row.phishing.brand}` : kind;
}

/** The one sentence that explains the decision. */
function useWhy(row: LogRow, listName: string | null | undefined): string {
  const { t } = useI18n();
  if (row.isBlocked) {
    if (row.phishing || row.reason === "phishing")
      return t("logs.hz.whyPhishing", { kind: phishingKind(row, t) || t("phishing.title") });
    if (row.reason === "threat_ip") return t("logs.hz.whyThreatIp");
    if (listName === undefined) return t("logs.hz.whyBlockedLoading");
    if (listName === null) return t("logs.hz.whyBlockedNoList");
    return t("logs.hz.whyList", { list: listName });
  }
  if (row.phishing) return t("logs.hz.whyWarned", { kind: phishingKind(row, t) });
  if (row.source === "cache") return t("logs.hz.whyCache");
  if (row.source === "rewrite")
    return row.addresses.length > 0
      ? t("logs.hz.whyRewrite", { to: row.addresses.join(", ") })
      : t("logs.hz.whyRewritePlain");
  if (row.source === "local") return t("logs.hz.whyLocal");
  if (row.responseCode === 2) return t("logs.hz.whyServfail");
  const recursive = !row.forwardedVia && row.resolver === RECURSIVE_RESOLVER;
  if (recursive)
    return row.responseCode === 3
      ? t("logs.hz.whyNxRecursive")
      : t("logs.hz.whyRecursive", { ms: row.durationMs });
  const via = row.forwardedVia ?? row.resolver;
  if (row.responseCode === 3)
    return via ? t("logs.hz.whyNxVia", { via }) : t("logs.hz.whyNx");
  if (row.forwardedVia)
    return t("logs.hz.whyForward", { name: row.forwardedVia, ms: row.durationMs });
  return row.resolver
    ? t("logs.hz.whyUpstream", { via: row.resolver, ms: row.durationMs })
    : t("logs.hz.whyUpstreamPlain", { ms: row.durationMs });
}

/** The decisive link labels carry a trailing arrow in the catalogue; the
 *  chevron icon replaces it here. */
function linkLabel(text: string): string {
  return text.replace(/\s*→\s*$/, "");
}

function stepState(step: TraceStep, row: LogRow, last: boolean): Station["state"] {
  if (step.outcome === "hit") return "stop";
  if (step.outcome === "warn") return "warn";
  if (last) return row.isBlocked ? "stop" : "end";
  return step.outcome === "pass" ? "pass" : "info";
}

/** Copy to clipboard, with a short "copied" confirmation. */
function CopyButton({ text }: { text: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const id = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(id);
  }, [copied]);
  return (
    <button
      type="button"
      className={styles.btnGhost}
      data-size="sm"
      onClick={() => {
        void navigator.clipboard
          ?.writeText(text)
          .then(() => setCopied(true))
          .catch(() => {
            /* clipboard blocked: nothing to confirm */
          });
      }}
    >
      <Icon name={copied ? "check" : "copy"} />
      <span aria-live="polite">{copied ? t("logs.hz.copied") : t("logs.hz.copy")}</span>
    </button>
  );
}

type ActionState = "idle" | "pending" | "done" | "error";

/** The detail for one log entry: decision, one-sentence reason, the route as
 *  stations, the fixes, then the full record. */
export function LogDetail({
  row,
  nodeLabel,
  showNode,
  onClose,
}: {
  row: LogRow;
  nodeLabel: string;
  showNode: boolean;
  onClose: () => void;
}) {
  const { t, lang } = useI18n();
  const { canEdit } = useAuth();
  const trace = useTrace(row);
  const classify = useClassify(row.name, row.isBlocked);
  const listName =
    classify === undefined ? undefined : classify === null ? null : (classify.name ?? blockListLabel(classify.list, lang));
  const why = useWhy(row, row.isBlocked ? listName : null);
  const [action, setAction] = useState<ActionState>("idle");
  const [deviceAction, setDeviceAction] = useState<ActionState>("idle");
  const [deviceTarget, setDeviceTarget] = useState("");
  const [customLists, setCustomLists] = useState<CustomListView[]>([]);
  const [listPickerOpen, setListPickerOpen] = useState(false);
  const [addedToList, setAddedToList] = useState<string | null>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const clientUsable = isAddress(row.client);
  const closeRef = useRef<HTMLButtonElement>(null);
  const deviceNoteRef = useRef<HTMLParagraphElement>(null);

  // Drawer and sheet layouts take focus; the side column leaves it on the row.
  useEffect(() => {
    if (window.matchMedia("(max-width: 1179px)").matches) closeRef.current?.focus();
  }, []);

  useEffect(() => {
    if (!canEdit) return;
    const controller = new AbortController();
    api.lists(controller.signal).then((v) => setCustomLists(v.customLists ?? [])).catch(() => {});
    return () => controller.abort();
  }, [canEdit]);

  useEffect(() => {
    if (!listPickerOpen) return;
    function onKey(e: KeyboardEvent) { if (e.key === "Escape") setListPickerOpen(false); }
    function onClick(e: MouseEvent) { if (pickerRef.current && !pickerRef.current.contains(e.target as Node)) setListPickerOpen(false); }
    document.addEventListener("keydown", onKey);
    document.addEventListener("mousedown", onClick);
    return () => { document.removeEventListener("keydown", onKey); document.removeEventListener("mousedown", onClick); };
  }, [listPickerOpen]);

  async function addToCustomList(listId: string, listName: string) {
    try {
      await api.addCustomListEntry(listId, row.name);
      setAddedToList(listName);
      setListPickerOpen(false);
    } catch { /* ignore */ }
  }

  async function act() {
    setAction("pending");
    try {
      if (row.isBlocked) await api.addAllow(row.name);
      else await api.addBlock(row.name);
      setAction("done");
    } catch {
      setAction("error");
    }
  }

  async function allowDevice() {
    setDeviceAction("pending");
    try {
      const result = await api.allowForClient(row.client, row.name);
      setDeviceTarget(result.target);
      setDeviceAction("done");
      window.requestAnimationFrame(() => deviceNoteRef.current?.focus());
    } catch {
      setDeviceAction("error");
    }
  }

  const deviceText = row.deviceName ?? row.ptrName;
  const stations: Station[] = [
    {
      key: "in",
      label: t("logs.hz.stIn"),
      value: nodeLabel ? `${t("logs.nodeBadge")} ${nodeLabel}` : t("logs.thisNode"),
      state: "pass",
    },
    {
      key: "dev",
      label: t("logs.hz.stDevice"),
      value: deviceText ? `${deviceText} (${row.client})` : row.client,
      state: "pass",
    },
  ];
  if (trace && trace.steps.length > 0) {
    trace.steps.forEach((step, index) => {
      const last = index === trace.steps.length - 1;
      const decisive = step.outcome === "hit" || step.outcome === "warn";
      const link = decisive ? STAGE_LINK[step.stage] : undefined;
      stations.push({
        key: `s${index}`,
        label: t(STAGE_KEY[step.stage]),
        value:
          step.stage === "source" && step.detail
            ? resolverLabel(step.detail)
            : (step.detail ?? t(OUTCOME_KEY[step.outcome])),
        state: stepState(step, row, last),
        link: link ? { to: link.to, label: linkLabel(t(link.label)) } : undefined,
      });
    });
  }
  const hasAnswer = trace?.steps.some((step) => step.stage === "answer");
  if (trace !== undefined && !hasAnswer) {
    stations.push({
      key: "answer",
      label: t("trace.stage.answer"),
      value: row.addresses.length > 0 ? `${row.rcode}, ${row.addresses.join(", ")}` : row.rcode,
      state: row.isBlocked ? "stop" : "end",
    });
  }

  return (
    <div className={styles.detailBody}>
      <button
        ref={closeRef}
        type="button"
        className={styles.detailClose}
        aria-label={t("logs.hz.close")}
        onClick={onClose}
      >
        <Icon name="x" />
      </button>
      <DecisionMark row={row} large />
      <h2 className={styles.detailDomain}>{row.name}</h2>
      <p className={styles.why}>{why}</p>

      {trace?.paused ? (
        <p className={styles.note} data-tone="warn" role="status">
          {t("logs.hz.tracePaused")}
        </p>
      ) : null}

      <ol className={styles.stations} aria-label={t("logs.hz.routeLabel")}>
        {stations.map((station, index) => (
          <li
            key={station.key}
            className={styles.station}
            data-state={station.state}
            style={{ "--i": index } as CSSProperties}
          >
            <span className={styles.stationKey}>{station.label}</span>
            <span className={styles.stationValue}>
              {station.value}
              {station.link ? (
                <Link className={styles.stationLink} to={station.link.to}>
                  {station.link.label}
                  <Icon name="chev" />
                </Link>
              ) : null}
            </span>
          </li>
        ))}
        {trace === undefined ? (
          <li className={styles.station} data-state="loading" aria-label={t("trace.loading")}>
            <span className={styles.skelLine} />
            <span className={styles.skelLine} />
          </li>
        ) : null}
      </ol>
      {trace !== undefined && (trace === null || trace.steps.length === 0) ? (
        <p className={styles.traceNote}>
          {row.origin ? t("trace.remote", { node: nodeLabel || row.origin.slice(0, 8) }) : t("trace.none")}
        </p>
      ) : null}

      {action === "done" ? (
        <p className={styles.note} role="status">
          <Icon name={row.isBlocked ? "check" : "block"} />
          {row.isBlocked ? t("logs.hz.allowDone") : t("logs.hz.denyDone")}
        </p>
      ) : null}

      {deviceAction === "done" ? (
        <p className={styles.note} role="status" ref={deviceNoteRef} tabIndex={-1}>
          <Icon name="check" />
          {t("logs.hz.allowDeviceDone", { device: row.deviceName ?? deviceTarget })}
        </p>
      ) : null}

      <div className={styles.detailActions}>
        {canEdit && action !== "done" ? (
          row.isBlocked ? (
            <button
              type="button"
              className={styles.btnPrimary}
              data-size="sm"
              data-busy={action === "pending" || undefined}
              disabled={action === "pending"}
              title={t("logs.hz.allowHint")}
              onClick={act}
            >
              {action !== "pending" && <Icon name="check" />}
              {action === "pending" ? t("logs.hz.saving") : t("logs.hz.allow")}
            </button>
          ) : (
            <button
              type="button"
              className={styles.btnDanger}
              data-size="sm"
              data-busy={action === "pending" || undefined}
              disabled={action === "pending"}
              title={t("logs.hz.denyHint")}
              onClick={act}
            >
              {action !== "pending" && <Icon name="block" />}
              {action === "pending" ? t("logs.hz.saving") : t("logs.hz.deny")}
            </button>
          )
        ) : null}
        {canEdit && row.isBlocked && action !== "done" && deviceAction !== "done" ? (
          <button
            type="button"
            className={styles.btnGhost}
            data-size="sm"
            data-busy={deviceAction === "pending" || undefined}
            disabled={!clientUsable || deviceAction === "pending"}
            title={
              !clientUsable
                ? t("logs.hz.allowDeviceNoClient")
                : row.deviceName
                  ? t("logs.hz.allowDeviceHint", { device: row.deviceName })
                  : t("logs.hz.allowDeviceNewHint")
            }
            onClick={allowDevice}
          >
            {deviceAction !== "pending" && <Icon name="check" />}
            {deviceAction === "pending" ? t("logs.hz.saving") : t("logs.hz.allowDevice")}
          </button>
        ) : null}
        <CopyButton text={row.name} />
        {canEdit && customLists.length > 0 && !addedToList ? (
          <div className={styles.listPickerWrap} ref={pickerRef}>
            <button type="button" className={styles.btnGhost} data-size="sm" onClick={() => setListPickerOpen(!listPickerOpen)}>
              <Icon name="plus" />
              {t("lists.addToList")}
            </button>
            {listPickerOpen ? (
              <div className={styles.listPicker}>
                {customLists.map((cl) => (
                  <button key={cl.id} type="button" className={styles.listPickerItem} onClick={() => void addToCustomList(cl.id, cl.name)}>
                    <span>{cl.emoji || "\uD83D\uDCCB"}</span> {cl.name}
                    <span className={styles.traceNote}>{cl.kind === "allow" ? t("lists.customKindAllow") : t("lists.customKindBlock")}</span>
                  </button>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}
        {addedToList ? (
          <span className={styles.note} role="status">
            <Icon name="check" />
            {t("lists.addedToList", { domain: row.name, list: addedToList })}
          </span>
        ) : null}
      </div>
      {canEdit && row.isBlocked && deviceAction === "idle" && action !== "done" && !row.deviceName ? (
        <p className={styles.traceNote}>
          {clientUsable ? t("logs.hz.allowDeviceNewHint") : t("logs.hz.allowDeviceNoClient")}
        </p>
      ) : null}
      {deviceAction === "error" ? (
        <p className={styles.fieldError} role="alert">
          {t("logDetail.saveError")}
        </p>
      ) : null}
      {action === "error" ? (
        <p className={styles.fieldError} role="alert">
          {t("logDetail.saveError")}
        </p>
      ) : null}

      <dl className={styles.meta}>
        <dt>{t("logDetail.time")}</dt>
        <dd className={styles.num}>{row.fullTime}</dd>

        <dt>{t("logs.hz.colDevice")}</dt>
        <dd>
          <span className={styles.metaClient}>
            <ClientName row={row} />
            <span className={styles.mono}>{row.client}</span>
          </span>
        </dd>

        <dt>{t("logs.hz.recordType")}</dt>
        <dd>
          {row.type}
          {row.typeDesc ? <span className={styles.metaHint}>{row.typeDesc}</span> : null}
        </dd>

        <dt>{t("logDetail.response")}</dt>
        <dd>
          {row.rcode}
          {row.rcodeDesc ? <span className={styles.metaHint}>{row.rcodeDesc}</span> : null}
        </dd>

        {row.transport ? (
          <>
            <dt>{t("logs.transport")}</dt>
            <dd>
              {transportLabel(row.transport)}
              <span className={styles.metaHint}>
                {t(`transportHint.${row.transport}` as MessageKey)}
              </span>
            </dd>
          </>
        ) : null}

        <dt>{t("logDetail.source")}</dt>
        <dd>
          {row.resolver === RECURSIVE_RESOLVER && !row.forwardedVia ? (
            resolverLabel(row.resolver)
          ) : (
            <>
              {row.sourceText}
              {row.forwardedVia ? `, ${t("logs.forwardedVia", { name: row.forwardedVia })}` : ""}
              {row.resolver ? `, ${row.resolver}` : ""}
            </>
          )}
        </dd>

        {row.isBlocked && classify ? (
          <>
            <dt>{t("logDetail.list")}</dt>
            <dd>{listName}</dd>
            <dt>{t("logDetail.rule")}</dt>
            <dd>
              <span className={styles.mono}>{classify.rule}</span>
              <span className={styles.metaHint}>{t("logDetail.ruleHint")}</span>
            </dd>
          </>
        ) : null}

        {row.phishing ? (
          <>
            <dt>{t("phishing.colVerdict")}</dt>
            <dd>
              {phishingKind(row, t)},{" "}
              {row.phishing.blocked ? t("phishing.badgeBlock") : t("phishing.badgeWarn")}
            </dd>
          </>
        ) : null}

        <dt>{t("logDetail.answers")}</dt>
        <dd className={styles.num}>{row.answers}</dd>

        {row.addresses.length > 0 ? (
          <>
            <dt>{t("logDetail.resolvedTo")}</dt>
            <dd className={styles.mono}>{row.addresses.join(", ")}</dd>
          </>
        ) : null}

        {row.networks && row.networks.length > 0 ? (
          <>
            <dt>{t("logs.hz.networks")}</dt>
            <dd>
              {row.watched ? (
                <span className={styles.tag} data-tone="warn" title={t("logs.watchedHint")}>
                  {t("logs.watchedBadge")}
                </span>
              ) : null}
              {row.networks.map((net, i) => (
                <span
                  key={i}
                  className={styles.metaNet}
                  title={
                    net.asn != null
                      ? `${countryName(net.country, lang)} · AS${net.asn}${net.org ? ` ${net.org}` : ""}`
                      : countryName(net.country, lang)
                  }
                >
                  {describeGeo(net, lang)}
                </span>
              ))}
            </dd>
          </>
        ) : null}

        <dt>{t("logDetail.duration")}</dt>
        <dd className={styles.num}>{row.durationMs} ms</dd>

        {showNode || row.origin ? (
          <>
            <dt>{t("trace.node")}</dt>
            <dd>{nodeLabel || row.origin?.slice(0, 8)}</dd>
          </>
        ) : null}
      </dl>
    </div>
  );
}
