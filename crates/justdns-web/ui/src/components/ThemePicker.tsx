import { useI18n } from "../lib/i18n";
import { useSkin, useTheme } from "../lib/theme";
import type { MessageKey } from "../lib/messages";
import styles from "./ThemePicker.module.css";

/** Row of theme swatches; one click switches the look. */
export function ThemePicker() {
  const { t } = useI18n();
  const { dark } = useTheme();
  const { skin, skins, setSkin } = useSkin();

  return (
    <div className={styles.row} role="group" aria-label={t("theme.title")}>
      {skins.map((entry) => {
        const [bg, surface, signal] = dark ? entry.swatch.dark : entry.swatch.light;
        const label = t(entry.labelKey as MessageKey);
        return (
          <button
            key={entry.id}
            type="button"
            className={styles.swatch}
            aria-pressed={skin === entry.id}
            title={label}
            aria-label={label}
            onClick={() => setSkin(entry.id)}
          >
            <span
              className={styles.disc}
              style={{ background: `linear-gradient(135deg, ${bg} 0 50%, ${surface} 50% 100%)` }}
              aria-hidden="true"
            >
              <i className={styles.dot} style={{ background: signal }} />
            </span>
          </button>
        );
      })}
    </div>
  );
}
