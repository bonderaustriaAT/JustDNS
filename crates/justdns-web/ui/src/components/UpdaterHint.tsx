import { useEffect, useId, useRef, useState } from "react";
import { useI18n } from "../lib/i18n";
import { copyText } from "../lib/home";
import styles from "./UpdaterHint.module.css";

/** Updater-Zustand einer Node, wie ihn Hello oder `/api/update` meldet. */
export interface UpdaterHintNode {
  key: string;
  /** Name und Adresse, im Cluster je Node; leer bei einer einzelnen Node. */
  label?: string;
  present: boolean;
  /** `false` = alter Updater; fehlt bei Nodes, die das noch nicht melden. */
  selfUpdate?: boolean;
  /** Container-ID des JustDNS-Containers (12 Hex-Zeichen). */
  containerId?: string;
  /** Unraid verwaltet seine Container selbst: dort kein Updater vorschlagen. */
  unraid?: boolean;
  /** Datenordner im Container (Vorgabe /data). */
  dataDir?: string;
}

type Need = "refresh" | "add";

/** Was die Node braucht; `null` = nichts zu tun oder unbekannt. */
export function updaterNeed(node: UpdaterHintNode): Need | null {
  if (!node.present) return node.unraid ? null : "add";
  if (node.selfUpdate === false) return "refresh";
  return null;
}

// Alte Compose-Installation: Ordner, Projekt und Compose-Dateien aus den Labels,
// ohne Compose-Plugin auf dem Host. Ein fester Updater-Tag in .env wird latest.
const REFRESH_COMMAND =
  `C=justdns-updater; ` +
  `D=$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project.working_dir"}}' $C) && ` +
  `P=$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' $C) && ` +
  `F=$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project.config_files"}}' $C) && ` +
  `[ -n "$D" ] && [ -n "$P" ] && [ -n "$F" ] && [ -d "$D" ] && ` +
  `docker run --rm -v /var/run/docker.sock:/var/run/docker.sock -v "$D:$D" -w "$D" ` +
  `-e COMPOSE_PROJECT_NAME="$P" -e COMPOSE_FILE="$F" -e COMPOSE_PATH_SEPARATOR=, docker:29-cli ` +
  `sh -c '[ -f .env ] && sed -i "s/^JUSTDNS_UPDATER_TAG=.*/JUSTDNS_UPDATER_TAG=latest/" .env; ` +
  `docker compose pull updater && docker compose up -d --no-deps updater' ` +
  `|| echo "justdns-updater: refresh failed, see the message above"`;

const HEX12 = /^[0-9a-f]{12}$/;
const SAFE_DIR = /^\/[A-Za-z0-9._/-]*$/;

// Name, Image-Repo und Datenvolume aus dem laufenden JustDNS lesen: der Name bleibt
// bei Updates gleich (die ID nicht), das Repo stimmt auch bei docker.io; nur das
// Datenvolume wird eingehängt, nicht /keys.
function addCommand(containerId?: string, dataDir?: string): string {
  const ref = containerId && HEX12.test(containerId) ? containerId : "justdns";
  const dir = dataDir && SAFE_DIR.test(dataDir) ? dataDir : "/data";
  return (
    `N=$(docker inspect -f '{{.Name}}' ${ref} | cut -c2-) && ` +
    `I=$(docker inspect -f '{{.Config.Image}}' "$N" | sed -e 's/@.*//' -e 's/:[^/]*$//') && ` +
    `V=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "${dir}"}}{{if .Name}}{{.Name}}{{else}}{{.Source}}{{end}}{{end}}{{end}}' "$N") && ` +
    `[ -n "$V" ] && ` +
    "docker run -d --name justdns-updater --restart unless-stopped " +
    "-v /var/run/docker.sock:/var/run/docker.sock " +
    `-v "$V:${dir}" -e JUSTDNS_DATA_DIR=${dir} -e JUSTDNS_CONTAINER="$N" -e JUSTDNS_IMAGE="$I" ` +
    "ghcr.io/bonderaustriaat/justdns-updater:latest"
  );
}

/** Container-ID aus dem Hello (Zahl) als 12 Hex-Zeichen. */
export function containerHex(id?: number): string | undefined {
  if (id === undefined || !Number.isSafeInteger(id) || id < 0 || id > 0xffffffffffff) return undefined;
  return id.toString(16).padStart(12, "0");
}

export function CopyLine({ text, label }: { text: string; label: string }) {
  const { t } = useI18n();
  const [state, setState] = useState<"idle" | "copied" | "manual">("idle");
  const pre = useRef<HTMLPreElement>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  async function copy() {
    window.clearTimeout(timer.current);
    if (await copyText(text)) {
      setState("copied");
      timer.current = window.setTimeout(() => setState("idle"), 2000);
      return;
    }
    // Ohne Zwischenablage (http): Text markieren, Strg+C bleibt dem User.
    if (pre.current) window.getSelection()?.selectAllChildren(pre.current);
    setState("manual");
  }

  return (
    <div className={styles.commandRow}>
      <pre ref={pre} className={styles.command}>
        {text}
      </pre>
      <button type="button" className={styles.copy} onClick={copy} aria-label={`${t("updaterHint.copy")}: ${label}`}>
        {t("updaterHint.copy")}
      </button>
      <span className={styles.copyState} role="status" aria-live="polite">
        {state === "copied" ? t("updaterHint.copied") : state === "manual" ? t("updaterHint.copyManual") : ""}
      </span>
    </div>
  );
}

/** Hinweis-Kasten: nur Nodes, deren Updater einmal erneuert werden muss. Leer = nichts. */
export function UpdaterHint({ nodes }: { nodes: UpdaterHintNode[] }) {
  const { t } = useI18n();
  const headingId = useId();
  const due = nodes
    .map((node) => ({ node, need: updaterNeed(node) }))
    .filter((row): row is { node: UpdaterHintNode; need: Need } => row.need !== null);
  if (due.length === 0) return null;
  const cluster = nodes.length > 1;

  return (
    <section className={styles.box} role="note" aria-labelledby={headingId}>
      <h3 id={headingId} className={styles.title}>
        {cluster ? t("updaterHint.titleCluster", { count: due.length }) : t("updaterHint.title")}
      </h3>
      <p className={styles.text}>{t("updaterHint.intro")}</p>
      <ul className={styles.list}>
        {due.map(({ node, need }) => (
          <li key={node.key} className={styles.item}>
            {node.label && <strong className={styles.node}>{node.label}</strong>}
            <p className={styles.text}>{need === "refresh" ? t("updaterHint.refresh") : t("updaterHint.add")}</p>
            <CopyLine
              text={need === "refresh" ? REFRESH_COMMAND : addCommand(node.containerId, node.dataDir)}
              label={node.label ?? t("updaterHint.title")}
            />
            {need === "add" && <p className={styles.foot}>{t("updaterHint.addName")}</p>}
          </li>
        ))}
      </ul>
      <p className={styles.foot}>{t("updaterHint.sudo")}</p>
      <p className={styles.foot}>{t("updaterHint.after")}</p>
    </section>
  );
}
