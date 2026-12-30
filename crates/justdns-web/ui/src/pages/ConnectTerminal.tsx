// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef, useState, type FormEvent } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

import { api, ApiError, apiErrorText, type ConnectHost } from "../lib/api";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import type { SkinId } from "../lib/theme";
import styles from "./JustConnect.module.css";

type ITheme = NonNullable<ConstructorParameters<typeof Terminal>[0]>["theme"];

const TERMINAL_THEMES: Record<SkinId, { light: ITheme; dark: ITheme }> = {
  horizont: {
    dark: {
      background: "#0a1a18",
      foreground: "#d7e6e0",
      cursor: "#4cc193",
      cursorAccent: "#0a1a18",
      selectionBackground: "rgba(76, 193, 147, 0.32)",
      black: "#0a1a18",
      red: "#e5686b",
      green: "#4cc193",
      yellow: "#e2b04a",
      blue: "#5b95dc",
      magenta: "#b38de0",
      cyan: "#4fc1c9",
      white: "#d7e6e0",
      brightBlack: "#5f736d",
      brightRed: "#f08a8c",
      brightGreen: "#76d8ae",
      brightYellow: "#f0c86e",
      brightBlue: "#86b3ea",
      brightMagenta: "#cbabef",
      brightCyan: "#7ad6dc",
      brightWhite: "#f4faf7",
    },
    light: {
      background: "#e3ece7",
      foreground: "#1a2e28",
      cursor: "#177a59",
      cursorAccent: "#e3ece7",
      selectionBackground: "rgba(23, 122, 89, 0.22)",
      black: "#1a2e28",
      red: "#b8373a",
      green: "#177a59",
      yellow: "#9a7210",
      blue: "#2b6ab0",
      magenta: "#7a4eb0",
      cyan: "#1a8e96",
      white: "#e3ece7",
      brightBlack: "#6b8880",
      brightRed: "#d04548",
      brightGreen: "#1f9970",
      brightYellow: "#b88a1a",
      brightBlue: "#3f80c8",
      brightMagenta: "#9468c8",
      brightCyan: "#25a0a8",
      brightWhite: "#f4faf7",
    },
  },
  nacht: {
    dark: {
      background: "#0c0f13",
      foreground: "#d0d8e0",
      cursor: "#6ea8e0",
      cursorAccent: "#0c0f13",
      selectionBackground: "rgba(110, 168, 224, 0.28)",
      black: "#0c0f13",
      red: "#e06070",
      green: "#50b888",
      yellow: "#d8a848",
      blue: "#6ea8e0",
      magenta: "#b080d8",
      cyan: "#50b8c8",
      white: "#d0d8e0",
      brightBlack: "#586878",
      brightRed: "#f08090",
      brightGreen: "#70d0a0",
      brightYellow: "#f0c060",
      brightBlue: "#90c0f0",
      brightMagenta: "#c8a0e8",
      brightCyan: "#70d0d8",
      brightWhite: "#e8f0f8",
    },
    light: {
      background: "#eceef1",
      foreground: "#1a2030",
      cursor: "#3f6ea8",
      cursorAccent: "#eceef1",
      selectionBackground: "rgba(63, 110, 168, 0.22)",
      black: "#1a2030",
      red: "#b03040",
      green: "#207050",
      yellow: "#907020",
      blue: "#3f6ea8",
      magenta: "#7050a0",
      cyan: "#207888",
      white: "#eceef1",
      brightBlack: "#607080",
      brightRed: "#c84858",
      brightGreen: "#2a8868",
      brightYellow: "#a88830",
      brightBlue: "#5888c0",
      brightMagenta: "#8868b8",
      brightCyan: "#2890a0",
      brightWhite: "#f0f4f8",
    },
  },
  bernstein: {
    dark: {
      background: "#161108",
      foreground: "#e0d4c0",
      cursor: "#e0a63c",
      cursorAccent: "#161108",
      selectionBackground: "rgba(224, 166, 60, 0.28)",
      black: "#161108",
      red: "#d86050",
      green: "#70b060",
      yellow: "#e0a63c",
      blue: "#6898c0",
      magenta: "#b878b0",
      cyan: "#50a8a0",
      white: "#e0d4c0",
      brightBlack: "#706050",
      brightRed: "#f07868",
      brightGreen: "#90c878",
      brightYellow: "#f0c060",
      brightBlue: "#88b0d8",
      brightMagenta: "#d090c8",
      brightCyan: "#68c0b8",
      brightWhite: "#f8f0e0",
    },
    light: {
      background: "#f4ece0",
      foreground: "#2a2018",
      cursor: "#9a5b14",
      cursorAccent: "#f4ece0",
      selectionBackground: "rgba(154, 91, 20, 0.22)",
      black: "#2a2018",
      red: "#a83828",
      green: "#4a7838",
      yellow: "#9a5b14",
      blue: "#3a6898",
      magenta: "#884888",
      cyan: "#2a7870",
      white: "#f4ece0",
      brightBlack: "#887868",
      brightRed: "#c05040",
      brightGreen: "#609050",
      brightYellow: "#b87a28",
      brightBlue: "#5080b0",
      brightMagenta: "#a060a0",
      brightCyan: "#409088",
      brightWhite: "#faf4e8",
    },
  },
  kontrast: {
    dark: {
      background: "#000000",
      foreground: "#f0f0f0",
      cursor: "#5fe0ab",
      cursorAccent: "#000000",
      selectionBackground: "rgba(95, 224, 171, 0.30)",
      black: "#000000",
      red: "#ff6070",
      green: "#5fe0ab",
      yellow: "#ffd060",
      blue: "#70b0ff",
      magenta: "#d080ff",
      cyan: "#60d8e0",
      white: "#f0f0f0",
      brightBlack: "#707070",
      brightRed: "#ff8898",
      brightGreen: "#80f0c0",
      brightYellow: "#ffe080",
      brightBlue: "#98c8ff",
      brightMagenta: "#e0a0ff",
      brightCyan: "#80e8f0",
      brightWhite: "#ffffff",
    },
    light: {
      background: "#ffffff",
      foreground: "#0a0a0a",
      cursor: "#0b4f36",
      cursorAccent: "#ffffff",
      selectionBackground: "rgba(11, 79, 54, 0.20)",
      black: "#0a0a0a",
      red: "#b01020",
      green: "#0b4f36",
      yellow: "#806000",
      blue: "#0050a0",
      magenta: "#6020a0",
      cyan: "#006068",
      white: "#ffffff",
      brightBlack: "#505050",
      brightRed: "#d02838",
      brightGreen: "#18684a",
      brightYellow: "#a07800",
      brightBlue: "#1868b8",
      brightMagenta: "#7838b8",
      brightCyan: "#187880",
      brightWhite: "#ffffff",
    },
  },
};

function getTerminalTheme(): ITheme {
  const root = document.documentElement;
  const skinAttr = root.getAttribute("data-skin");
  const skin: SkinId = (skinAttr as SkinId) || "horizont";
  const themeAttr = root.getAttribute("data-theme");
  const dark = themeAttr === "dark" || (!themeAttr && window.matchMedia?.("(prefers-color-scheme: dark)").matches);
  return TERMINAL_THEMES[skin][dark ? "dark" : "light"];
}

/** What the tab and tree dot show. */
export type SessionStatus = "connecting" | "prompt" | "ready" | "ended";

type Phase =
  | { kind: "connecting" }
  | { kind: "totp"; failed: boolean }
  | { kind: "hostKey"; key: string }
  | { kind: "password"; retry: boolean }
  | { kind: "challenge"; name: string; instructions: string; prompts: { prompt: string; echo: boolean }[] }
  | { kind: "ready" }
  | { kind: "closed"; exitStatus: number | null }
  | { kind: "error"; message: string };

type ServerMsg =
  | { type: "hostKey"; key: string }
  | { type: "hostKeyTrusted"; key: string }
  | { type: "askPassword"; retry: boolean }
  | { type: "challenge"; name: string; instructions: string; prompts: { prompt: string; echo: boolean }[] }
  | { type: "ready" }
  | { type: "error"; code: string; message: string }
  | { type: "closed"; exitStatus: number | null };

const ERROR_KEYS: Record<string, MessageKey> = {
  targetNotAllowed: "connect.error.targetNotAllowed",
  unreachable: "connect.error.unreachable",
  hostKeyChanged: "connect.error.hostKeyChanged",
  hostKeyUnknown: "connect.error.hostKeyUnknown",
  hostKeyRejected: "connect.error.hostKeyRejected",
  authFailed: "connect.error.authFailed",
  timeout: "connect.error.timeout",
  failed: "connect.error.failed",
};


function statusOf(phase: Phase): SessionStatus {
  switch (phase.kind) {
    case "connecting":
      return "connecting";
    case "totp":
    case "hostKey":
    case "password":
    case "challenge":
      return "prompt";
    case "ready":
      return "ready";
    default:
      return "ended";
  }
}

/** One SSH session: xterm.js plus the WebSocket to `/api/connect/ws`. */
export default function ConnectTerminal({
  host,
  active,
  onStatus,
  onHostKeyTrusted,
}: {
  host: ConnectHost;
  active: boolean;
  onStatus: (status: SessionStatus) => void;
  onHostKeyTrusted: () => void;
}) {
  const { t } = useI18n();
  const boxRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const codeRef = useRef<string | undefined>(undefined);
  const [attempt, setAttempt] = useState(0);
  const [phase, setPhase] = useState<Phase>({ kind: "connecting" });
  const [secret, setSecret] = useState("");

  // Latest callbacks without re-running the session effect.
  const onStatusRef = useRef(onStatus);
  onStatusRef.current = onStatus;
  const onTrustedRef = useRef(onHostKeyTrusted);
  onTrustedRef.current = onHostKeyTrusted;

  const target = `${host.username}@${host.address}${host.port === 22 ? "" : `:${host.port}`}`;

  function send(message: object | Uint8Array<ArrayBuffer>) {
    const ws = wsRef.current;
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    ws.send(message instanceof Uint8Array ? message : JSON.stringify(message));
  }

  function fit() {
    const box = boxRef.current;
    if (!box || box.offsetWidth === 0 || box.offsetHeight === 0) return;
    fitRef.current?.fit();
  }

  // Terminal: created once per tab.
  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const term = new Terminal({
      theme: getTerminalTheme(),
      fontFamily: '"IBM Plex Mono", ui-monospace, Consolas, monospace',
      fontSize: 15,
      lineHeight: 1.25,
      cursorBlink: true,
      scrollback: 10000,
      rightClickSelectsWord: true,
      allowProposedApi: false,
    });

    // Ctrl+Shift+C = kopieren, Ctrl+Shift+V = einfuegen
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown") return true;
      const mod = event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey;
      if (mod && event.code === "KeyC" && term.hasSelection()) {
        void navigator.clipboard.writeText(term.getSelection());
        return false;
      }
      if (mod && event.code === "KeyV") {
        void navigator.clipboard.readText().then((text) => { if (text) term.paste(text); });
        return false;
      }
      // macOS: Cmd+C/V
      if (event.metaKey && !event.ctrlKey && !event.altKey) {
        if (event.code === "KeyC" && term.hasSelection()) {
          void navigator.clipboard.writeText(term.getSelection());
          return false;
        }
        if (event.code === "KeyV") {
          void navigator.clipboard.readText().then((text) => { if (text) term.paste(text); });
          return false;
        }
      }
      return true;
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(box);
    termRef.current = term;
    fitRef.current = fitAddon;
    fit();
    void document.fonts?.ready.then(fit);

    const encoder = new TextEncoder();
    const data = term.onData((text) => send(encoder.encode(text)));
    const resize = term.onResize(({ cols, rows }) => send({ type: "resize", cols, rows }));

    // Rechtsklick-Kontextmenue: kopieren/einfuegen
    function onContextMenu(event: MouseEvent) {
      if (!term.hasSelection()) return;
      event.preventDefault();
      void navigator.clipboard.writeText(term.getSelection());
    }
    box.addEventListener("contextmenu", onContextMenu);

    const observer = new ResizeObserver(() => fit());
    observer.observe(box);
    return () => {
      box.removeEventListener("contextmenu", onContextMenu);
      observer.disconnect();
      data.dispose();
      resize.dispose();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, []);

  // Sync terminal colors when skin or light/dark changes.
  useEffect(() => {
    const root = document.documentElement;
    const apply = () => {
      const term = termRef.current;
      if (term) term.options.theme = getTerminalTheme();
    };
    const observer = new MutationObserver(apply);
    observer.observe(root, { attributes: true, attributeFilter: ["data-skin", "data-theme"] });
    const media = window.matchMedia?.("(prefers-color-scheme: dark)");
    media?.addEventListener("change", apply);
    return () => {
      observer.disconnect();
      media?.removeEventListener("change", apply);
    };
  }, []);

  // Session: one ticket + socket per attempt.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    let cancelled = false;
    let ended = false;
    if (attempt > 0) term.reset();
    setPhase({ kind: "connecting" });
    const code = codeRef.current;
    codeRef.current = undefined;

    api
      .openConnectSession({ host: host.id, cols: term.cols, rows: term.rows, code })
      .then(({ ticket }) => {
        if (cancelled) return;
        const scheme = window.location.protocol === "https:" ? "wss:" : "ws:";
        const ws = new WebSocket(
          `${scheme}//${window.location.host}/api/connect/ws?ticket=${encodeURIComponent(ticket)}`,
        );
        ws.binaryType = "arraybuffer";
        wsRef.current = ws;
        let opened = false;
        ws.onopen = () => {
          opened = true;
        };
        ws.onmessage = (event) => {
          if (typeof event.data !== "string") {
            term.write(new Uint8Array(event.data as ArrayBuffer));
            return;
          }
          let msg: ServerMsg;
          try {
            msg = JSON.parse(event.data) as ServerMsg;
          } catch {
            return;
          }
          switch (msg.type) {
            case "hostKey":
              setPhase({ kind: "hostKey", key: msg.key });
              break;
            case "hostKeyTrusted":
              setPhase({ kind: "connecting" });
              onTrustedRef.current();
              break;
            case "askPassword":
              setSecret("");
              setPhase({ kind: "password", retry: msg.retry });
              break;
            case "challenge":
              setSecret("");
              setPhase({ kind: "challenge", name: msg.name, instructions: msg.instructions, prompts: msg.prompts });
              break;
            case "ready":
              setPhase({ kind: "ready" });
              fit();
              send({ type: "resize", cols: term.cols, rows: term.rows });
              term.focus();
              break;
            case "error": {
              ended = true;
              const key = ERROR_KEYS[msg.code];
              setPhase({ kind: "error", message: key ? t(key) : msg.message });
              break;
            }
            case "closed":
              ended = true;
              setPhase({ kind: "closed", exitStatus: msg.exitStatus ?? null });
              break;
          }
        };
        ws.onclose = () => {
          if (wsRef.current === ws) wsRef.current = null;
          setSecret("");
          if (!ended && !cancelled) {
            setPhase({ kind: "error", message: t(opened ? "connect.error.socket" : "connect.error.socketBlocked") });
          }
        };
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        if (error instanceof ApiError && error.status === 428) {
          setSecret("");
          setPhase({ kind: "totp", failed: false });
          return;
        }
        if (code && error instanceof ApiError && (error.status === 401 || error.status === 403)) {
          setSecret("");
          setPhase({ kind: "totp", failed: true });
          return;
        }
        const message = apiErrorText(error) ?? String(error);
        if (error instanceof ApiError && error.status === 403 && message.includes("two-factor")) {
          setPhase({ kind: "error", message: t("connect.error.mfaMissing") });
          return;
        }
        setPhase({ kind: "error", message: t("connect.error.start", { message }) });
      });

    return () => {
      cancelled = true;
      const ws = wsRef.current;
      wsRef.current = null;
      if (ws) {
        if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "close" }));
        ws.close();
      }
    };
    // t only changes with the language; a live session must not restart then.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [attempt, host.id]);

  useEffect(() => {
    onStatusRef.current(statusOf(phase));
  }, [phase]);

  // Visible again: size and focus.
  useEffect(() => {
    if (!active) return;
    requestAnimationFrame(() => {
      fit();
      if (phase.kind === "ready") termRef.current?.focus();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  function trust(accept: boolean) {
    send({ type: "trust", accept });
    setPhase({ kind: "connecting" });
  }

  function submitPassword(event: FormEvent) {
    event.preventDefault();
    if (!secret) return;
    send({ type: "password", password: secret });
    setSecret("");
    setPhase({ kind: "connecting" });
  }

  function submitChallenge(event: FormEvent) {
    event.preventDefault();
    if (!secret) return;
    send({ type: "challengeResponse", responses: [secret] });
    setSecret("");
    setPhase({ kind: "connecting" });
  }

  function submitCode(event: FormEvent) {
    event.preventDefault();
    const code = secret.trim();
    if (!code) return;
    codeRef.current = code;
    setSecret("");
    setAttempt((n) => n + 1);
  }

  function cancelPrompt() {
    const ws = wsRef.current;
    wsRef.current = null;
    setSecret("");
    if (ws) {
      ws.onclose = null;
      if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "close" }));
      ws.close();
    }
    setPhase({ kind: "closed", exitStatus: null });
  }

  const [alg, fingerprint] =
    phase.kind === "hostKey" ? splitKey(phase.key) : ["", ""];

  return (
    <div className={styles.session} hidden={!active}>
      <div ref={boxRef} className={styles.xterm} />

      {phase.kind === "connecting" ? (
        <div className={styles.sessionNote} role="status">
          <span className={styles.spinner} aria-hidden="true" />
          {t("connect.state.connecting", { target })}
        </div>
      ) : null}

      {phase.kind === "hostKey" ? (
        <div className={styles.scrim}>
          <div className={styles.card} role="dialog" aria-modal="true" aria-labelledby={`hk-${host.id}`}>
            <h3 id={`hk-${host.id}`} className={styles.cardTitle}>
              <span className={styles.warnIcon} aria-hidden="true">!</span>
              {t("connect.hostKey.title", { name: host.name })}
            </h3>
            <p className={styles.cardText}>{t("connect.hostKey.text")}</p>
            <div className={styles.fingerprint}>
              <small>
                {alg} · {host.address}:{host.port}
              </small>
              {fingerprint}
            </div>
            <p className={styles.warnBox}>{t("connect.hostKey.warn")}</p>
            <div className={styles.cardActions}>
              <button type="button" className={styles.ghostButton} onClick={() => trust(false)} autoFocus>
                {t("connect.cancel")}
              </button>
              <button type="button" className={styles.primaryButton} onClick={() => trust(true)}>
                {t("connect.hostKey.trust")}
              </button>
            </div>
          </div>
        </div>
      ) : null}

      {phase.kind === "password" || phase.kind === "totp" ? (
        <div className={styles.scrim}>
          <form
            className={styles.card}
            onSubmit={phase.kind === "password" ? submitPassword : submitCode}
            aria-labelledby={`pw-${host.id}`}
          >
            <h3 id={`pw-${host.id}`} className={styles.cardTitle}>
              {phase.kind === "password"
                ? t("connect.password.title", { target })
                : t("connect.totp.title")}
            </h3>
            {phase.kind === "totp" ? <p className={styles.cardText}>{t("connect.totp.text")}</p> : null}
            {(phase.kind === "password" && phase.retry) || (phase.kind === "totp" && phase.failed) ? (
              <p className={styles.errorText} role="alert">
                {phase.kind === "password" ? t("connect.password.retry") : t("connect.error.authFailed")}
              </p>
            ) : null}
            <label className={styles.field}>
              <span className={styles.label}>
                {phase.kind === "password" ? t("connect.password.label") : t("connect.totp.label")}
              </span>
              <input
                className={styles.input}
                type={phase.kind === "password" ? "password" : "text"}
                inputMode={phase.kind === "totp" ? "numeric" : undefined}
                autoComplete={phase.kind === "totp" ? "one-time-code" : "off"}
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
                autoFocus
              />
            </label>
            <div className={styles.cardActions}>
              <button type="button" className={styles.ghostButton} onClick={cancelPrompt}>
                {t("connect.cancel")}
              </button>
              <button type="submit" className={styles.primaryButton} disabled={!secret}>
                {phase.kind === "password" ? t("connect.password.submit") : t("connect.totp.submit")}
              </button>
            </div>
          </form>
        </div>
      ) : null}

      {phase.kind === "challenge" ? (
        <div className={styles.scrim}>
          <form
            className={styles.card}
            onSubmit={submitChallenge}
            aria-labelledby={`ch-${host.id}`}
          >
            <h3 id={`ch-${host.id}`} className={styles.cardTitle}>
              {phase.name || t("connect.challenge.title")}
            </h3>
            {phase.instructions ? <p className={styles.cardText}>{phase.instructions}</p> : null}
            {phase.prompts.map((p, i) => (
              <label key={i} className={styles.field}>
                <span className={styles.label}>{p.prompt}</span>
                <input
                  className={styles.input}
                  type={p.echo ? "text" : "password"}
                  autoComplete="off"
                  value={secret}
                  onChange={(e) => setSecret(e.target.value)}
                  autoFocus={i === 0}
                />
              </label>
            ))}
            <div className={styles.cardActions}>
              <button type="button" className={styles.ghostButton} onClick={cancelPrompt}>
                {t("connect.cancel")}
              </button>
              <button type="submit" className={styles.primaryButton} disabled={!secret}>
                {t("connect.challenge.submit")}
              </button>
            </div>
          </form>
        </div>
      ) : null}

      {phase.kind === "error" || phase.kind === "closed" ? (
        <div className={styles.endBar} role="status">
          <span className={phase.kind === "error" ? styles.endError : undefined}>
            {phase.kind === "error"
              ? phase.message
              : phase.exitStatus === null
                ? t("connect.state.closed")
                : t("connect.state.closedStatus", { code: String(phase.exitStatus) })}
          </span>
          <button type="button" className={styles.ghostButtonSm} onClick={() => setAttempt((n) => n + 1)}>
            {t("connect.reconnect")}
          </button>
        </div>
      ) : null}
    </div>
  );
}

function splitKey(key: string): [string, string] {
  const space = key.indexOf(" ");
  if (space < 0) return ["", key];
  const alg = key.slice(0, space).replace(/^ssh-/, "").toUpperCase();
  return [alg, key.slice(space + 1)];
}
