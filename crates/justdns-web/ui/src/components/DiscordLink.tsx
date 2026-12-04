import { useI18n } from "../lib/i18n";
import styles from "./DiscordLink.module.css";

export const DISCORD_URL = "https://discord.gg/nbGQkjyz8B";

/** Einladung in die Discord-Community. */
export function DiscordLink({ pill }: { pill?: boolean }) {
  const { t } = useI18n();
  return (
    <a
      className={styles.link}
      data-pill={pill || undefined}
      href={DISCORD_URL}
      target="_blank"
      rel="noopener noreferrer"
    >
      <svg className={styles.icon} viewBox="0 0 24 24" aria-hidden="true">
        <path d="M19.3 5.3A16.6 16.6 0 0 0 15.2 4l-.5 1a15.4 15.4 0 0 0-5.4 0l-.5-1a16.6 16.6 0 0 0-4.1 1.3C2.1 9.2 1.4 13 1.7 16.7a16.8 16.8 0 0 0 5 2.5l1.1-1.7a10.7 10.7 0 0 1-1.7-.8l.4-.3a11.9 11.9 0 0 0 11 0l.4.3c-.5.3-1.1.6-1.7.8l1.1 1.7a16.7 16.7 0 0 0 5-2.5c.4-4.3-.7-8-3-11.4ZM8.5 14.5c-1 0-1.8-.9-1.8-2s.8-2 1.8-2 1.8.9 1.8 2-.8 2-1.8 2Zm7 0c-1 0-1.8-.9-1.8-2s.8-2 1.8-2 1.8.9 1.8 2-.8 2-1.8 2Z" />
      </svg>
      <span>{t("community.discord")}</span>
    </a>
  );
}
