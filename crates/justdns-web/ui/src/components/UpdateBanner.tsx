import { useEffect, useState } from "react";
import { Link } from "react-router-dom";

import { api } from "../lib/api";
import { useI18n } from "../lib/i18n";
import { useAuth } from "../state/auth";
import styles from "./UpdateBanner.module.css";

const DISMISS_KEY = "justdns.updateDismissed";

/** A quiet, dismissible banner that appears for admins when a newer release is
 *  available, linking to the System page where the one-click update lives. The
 *  dismissal remembers what an update would install, so the banner returns when a
 *  newer one ships — and also after a staged step on a very old install, where the
 *  newest release stays out of reach for one more update.
 *  Non-admins never see it (only an admin can update). */
export function UpdateBanner() {
  const { t } = useI18n();
  const { isAdmin } = useAuth();
  /** The newest release, for the text. */
  const [version, setVersion] = useState<string | null>(null);
  /** What an update would install now: the tested step, else the newest release. */
  const [target, setTarget] = useState<string | null>(null);

  useEffect(() => {
    if (!isAdmin) return;
    const controller = new AbortController();
    api
      .getUpdate(controller.signal)
      .then((info) => {
        if (!info.updateAvailable || !info.latestVersion) return;
        let dismissed: string | null = null;
        try {
          dismissed = localStorage.getItem(DISMISS_KEY);
        } catch {
          dismissed = null;
        }
        // Gemerkt wird, was ein Update wirklich installiert. Bei einem alten Stand
        // ist das eine Zwischenstufe: wer nur die neueste Version merkt, sieht nach
        // dem Schritt kein Banner mehr, obwohl die nächste Stufe schon fällig ist.
        const next = info.nextStep?.trim() || info.latestVersion;
        if (dismissed !== next) {
          setVersion(info.latestVersion);
          setTarget(next);
        }
      })
      .catch(() => {
        /* No banner if the check is unavailable. */
      });
    return () => controller.abort();
  }, [isAdmin]);

  if (!version) return null;

  function dismiss() {
    try {
      if (target) localStorage.setItem(DISMISS_KEY, target);
    } catch {
      /* A browser refusing storage simply re-shows the banner next load. */
    }
    setVersion(null);
  }

  return (
    <div className={styles.banner} role="region" aria-label={t("update.cardTitle")}>
      <svg className={styles.sig} viewBox="0 0 12 12" aria-hidden="true">
        <circle cx="6" cy="6" r="5" />
        <circle className={styles.core} cx="6" cy="6" r="2" />
      </svg>
      <span className={styles.title}>{t("update.bannerTitle", { version })}</span>
      <div className={styles.actions}>
        <Link className={styles.view} to="/system" onClick={() => setVersion(null)}>
          {t("update.bannerAction")}
        </Link>
        <button type="button" className={styles.later} onClick={dismiss}>
          {t("update.bannerDismiss")}
        </button>
      </div>
    </div>
  );
}
