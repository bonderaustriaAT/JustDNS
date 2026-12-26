import { useState, useEffect, type FormEvent, type ReactNode } from "react";

import { api, ApiError, type OidcProviderInfo } from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import { DiscordLink } from "../components/DiscordLink";
import { MfaEnroll } from "../components/MfaEnroll";
import styles from "./Auth.module.css";

type Phase = "password" | "mfa" | "enroll";

/** Ring mark, same drawing as the top bar. */
export function AuthBrand() {
  return (
    <span className={styles.brand}>
      <svg className={styles.mark} viewBox="0 0 32 32" aria-hidden="true">
        <circle className={styles.markRing} cx="16" cy="16" r="12" />
        <circle className={styles.markCore} cx="16" cy="16" r="5.5" />
      </svg>
      <span className={styles.wordmark}>JustDNS</span>
    </span>
  );
}

/** Calm horizon behind the entry pages: two hills and a drawn horizon line. */
function Horizon() {
  return (
    <svg className={styles.horizon} viewBox="0 0 1440 420" preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      <defs>
        <linearGradient id="auth-hill-back" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" className={styles.stopBackTop} />
          <stop offset="1" className={styles.stopFade} />
        </linearGradient>
        <linearGradient id="auth-hill-front" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" className={styles.stopFrontTop} />
          <stop offset="0.85" className={styles.stopFade} />
        </linearGradient>
        <radialGradient id="auth-sun" cx="0.5" cy="0.5" r="0.5">
          <stop offset="0" className={styles.stopSun} />
          <stop offset="1" className={styles.stopSunFade} />
        </radialGradient>
      </defs>
      <circle className={styles.sun} cx="1130" cy="210" r="260" fill="url(#auth-sun)" />
      <path
        className={styles.hillBack}
        fill="url(#auth-hill-back)"
        d="M0 250C150 214 260 150 420 160S690 250 860 236 1130 140 1290 132 1400 160 1440 170V420H0Z"
      />
      <path
        className={styles.hillFront}
        fill="url(#auth-hill-front)"
        d="M0 318C170 300 300 250 470 262S760 330 960 318 1250 252 1440 262V420H0Z"
      />
      <path
        className={styles.line}
        pathLength={1}
        d="M0 318C170 300 300 250 470 262S760 330 960 318 1250 252 1440 262"
      />
    </svg>
  );
}

/** Shared frame of login and setup: brand on top, content centred, horizon below. */
export function AuthFrame({
  aside,
  wide,
  children,
}: {
  aside?: ReactNode;
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={styles.screen}>
      <Horizon />
      <header className={styles.top}>
        <AuthBrand />
        <div className={styles.topAside}>
          {aside}
          <DiscordLink pill />
        </div>
      </header>
      <main className={styles.center}>
        <div className={styles.column} data-wide={wide || undefined}>
          {children}
        </div>
      </main>
    </div>
  );
}

function ErrorNote({ text }: { text: string }) {
  return (
    <p className={styles.error} role="alert">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <circle cx="12" cy="12" r="8.5" />
        <path d="M12 8v4.5M12 15.8v.01" />
      </svg>
      <span>{text}</span>
    </p>
  );
}

export function Login() {
  const { login, completeLogin } = useAuth();
  const { t } = useI18n();
  const [phase, setPhase] = useState<Phase>("password");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [remember, setRemember] = useState(false);
  const [busy, setBusy] = useState(false);
  const [oidcProviders, setOidcProviders] = useState<OidcProviderInfo[]>([]);

  useEffect(() => {
    const ac = new AbortController();
    api.oidcProviders(ac.signal).then(setOidcProviders).catch(() => {});
    return () => ac.abort();
  }, []);

  async function onPassword(event: FormEvent) {
    event.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const status = await login(username, password, remember);
      if (status === "mfa") setPhase("mfa");
      else if (status === "enroll") setPhase("enroll");
      // "authenticated" re-renders the app into the dashboard; nothing to do.
      setBusy(false);
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 429) {
        setError(t("auth.tooManyAttempts"));
      } else if (
        cause instanceof ApiError &&
        cause.status === 403 &&
        cause.detail.toLowerCase().includes("portal")
      ) {
        setError(t("auth.portalOnly"));
      } else if (cause instanceof ApiError && cause.status === 401) {
        setError(t("auth.wrongCredentials"));
      } else {
        setError(t("auth.loginFailed"));
      }
      setBusy(false);
    }
  }

  async function onMfa(event: FormEvent) {
    event.preventDefault();
    setError(null);
    setBusy(true);
    try {
      await api.loginMfa(code.trim());
      await completeLogin();
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 429) {
        setError(t("auth.tooManyAttempts"));
      } else {
        setError(t("auth.invalidCode"));
      }
      setBusy(false);
    }
  }

  function backToPassword() {
    setPhase("password");
    setPassword("");
    setCode("");
    setError(null);
    setBusy(false);
  }

  return (
    <AuthFrame wide={phase === "enroll"}>
      {phase === "password" && (
        <>
          <div className={styles.intro}>
            <h1 className={styles.title}>{t("auth.loginTitle")}</h1>
            <p className={styles.lede}>{t("auth.loginLede")}</p>
          </div>
          <form className={styles.card} onSubmit={onPassword}>
            {error && <ErrorNote text={error} />}
            <label className={styles.field}>
              <span className={styles.label}>{t("auth.username")}</span>
              <input
                className={styles.input}
                type="text"
                autoComplete="username"
                autoFocus
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                required
              />
            </label>
            <label className={styles.field}>
              <span className={styles.label}>{t("auth.password")}</span>
              <input
                className={styles.input}
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
              />
            </label>
            <label className={styles.remember}>
              <input
                type="checkbox"
                checked={remember}
                onChange={(e) => setRemember(e.target.checked)}
              />
              <span>{t("auth.rememberDevice")}</span>
            </label>
            <button className={styles.submit} type="submit" disabled={busy} data-busy={busy || undefined}>
              {busy ? t("auth.signingIn") : t("auth.signIn")}
            </button>
          </form>
          {oidcProviders.length > 0 && (
            <div className={styles.oidcSection}>
              <div className={styles.divider}>
                <span>{t("auth.orContinueWith")}</span>
              </div>
              {oidcProviders.map((p) => (
                <a
                  key={p.id}
                  className={styles.oidcButton}
                  href={`/api/auth/oidc/${encodeURIComponent(p.id)}/login`}
                >
                  <svg viewBox="0 0 24 24" aria-hidden="true" className={styles.oidcIcon}>
                    <path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm-1 14.5v-9l7 4.5-7 4.5Z" />
                  </svg>
                  {p.displayName}
                </a>
              ))}
            </div>
          )}
        </>
      )}

      {phase === "mfa" && (
        <>
          <div className={styles.intro}>
            <h1 className={styles.title}>{t("auth.mfaTitle")}</h1>
            <p className={styles.lede}>{t("auth.mfaLede")}</p>
          </div>
          <form className={styles.card} onSubmit={onMfa}>
            {error && <ErrorNote text={error} />}
            <label className={styles.field}>
              <span className={styles.label}>{t("auth.code")}</span>
              <input
                className={`${styles.input} ${styles.code}`}
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                autoFocus
                value={code}
                onChange={(e) => setCode(e.target.value)}
                placeholder="000000"
                required
              />
            </label>
            <button className={styles.submit} type="submit" disabled={busy} data-busy={busy || undefined}>
              {busy ? t("auth.verifying") : t("auth.verify")}
            </button>
            <button type="button" className={styles.linkButton} onClick={backToPassword}>
              {t("auth.backToLogin")}
            </button>
          </form>
        </>
      )}

      {phase === "enroll" && (
        <>
          <div className={styles.intro}>
            <h1 className={styles.title}>{t("auth.enrollTitle")}</h1>
            <p className={styles.lede}>{t("auth.enrollLede")}</p>
          </div>
          <div className={styles.card}>
            <MfaEnroll
              begin={() => api.enrollBegin()}
              confirm={async (c) => {
                await api.enrollConfirm(c);
              }}
              onDone={() => completeLogin()}
              doneLabel={t("auth.verify")}
            />
            <button type="button" className={styles.linkButton} onClick={backToPassword}>
              {t("auth.backToLogin")}
            </button>
          </div>
        </>
      )}
    </AuthFrame>
  );
}

export { ErrorNote as AuthError };
