import { useEffect, useMemo, useRef, useState, type DragEvent } from "react";

import { Modal } from "../components/Modal";
import type { HomeColor, HomeIcon, HomeIconKind, HomeSymbol } from "../lib/api";
import {
  defaultIcon,
  HOME_COLOR_KEYS,
  HOME_COLORS,
  HOME_LIMITS,
  iconProblem,
  IMAGE_ACCEPT,
  imageToDataUrl,
  loadBrands,
  utf8Length,
} from "../lib/home";
import type { HomeBrand } from "../lib/homeBrands";
import { useI18n } from "../lib/i18n";
import type { MessageKey } from "../lib/messages";
import { BrandGlyph, HomeIconView, SymbolGlyph, UI } from "./HomeIcon";
import styles from "./JustHome.module.css";

const TABS: { kind: HomeIconKind; key: MessageKey }[] = [
  { kind: "symbol", key: "home.icon.tab.symbol" },
  { kind: "brand", key: "home.icon.tab.brand" },
  { kind: "emoji", key: "home.icon.tab.emoji" },
  { kind: "image", key: "home.icon.tab.image" },
  { kind: "letter", key: "home.icon.tab.letter" },
];

const EMOJIS = [
  "🏠", "🎬", "🍿", "🎵", "🎧", "📷", "🖼️", "📁",
  "☁️", "🖨️", "🔒", "🔑", "🛡️", "📊", "📈", "🖥️",
  "💻", "📱", "🎮", "📺", "📚", "🍳", "🛒", "💡",
  "🌡️", "🔌", "⚙️", "🧰", "📦", "🗄️", "📡", "🌐",
  "✉️", "📅", "📝", "💬", "🎨", "🚗", "🐳", "🔔",
  "⭐", "❤️", "🌿", "🐶", "👶", "🎲", "🏃", "☀️",
];

const BRAND_RESULTS = 96;

/** Short human label for an icon, e.g. "Wolke · Blau". */
export function iconLabel(
  icon: HomeIcon,
  symbols: HomeSymbol[],
  t: (key: MessageKey, vars?: Record<string, string | number>) => string,
): string {
  let what: string;
  switch (icon.kind) {
    case "symbol":
      what = symbols.find((item) => item.id === icon.name)?.label ?? icon.name;
      break;
    case "brand":
      what = icon.name;
      break;
    case "emoji":
      what = icon.value;
      break;
    case "image":
      what = t("home.icon.tab.image");
      break;
    default:
      what = t("home.icon.letterLabel", { value: icon.value });
  }
  return `${what} · ${t(HOME_COLOR_KEYS[icon.color])}`;
}

export function HomeIconPicker({
  icon,
  title,
  subtitle,
  symbols,
  onClose,
  onApply,
}: {
  icon: HomeIcon;
  title: string;
  subtitle: string;
  symbols: HomeSymbol[];
  onClose: () => void;
  onApply: (icon: HomeIcon) => void;
}) {
  const { t } = useI18n();
  const [tab, setTab] = useState<HomeIconKind>(icon.kind);
  const [draft, setDraft] = useState<HomeIcon>(icon);
  const [query, setQuery] = useState("");
  const [brands, setBrands] = useState<HomeBrand[] | null>(null);
  const [brandError, setBrandError] = useState(false);
  const [imageError, setImageError] = useState<MessageKey | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (tab !== "brand" || brands) return;
    let live = true;
    loadBrands()
      .then((list) => {
        if (live) setBrands(list);
      })
      .catch(() => {
        if (live) setBrandError(true);
      });
    return () => {
      live = false;
    };
  }, [tab, brands]);

  useEffect(() => setQuery(""), [tab]);

  // A file dropped beside the drop zone must not open in the browser.
  useEffect(() => {
    const guard = (event: globalThis.DragEvent) => {
      if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
    };
    window.addEventListener("dragover", guard);
    window.addEventListener("drop", guard);
    return () => {
      window.removeEventListener("dragover", guard);
      window.removeEventListener("drop", guard);
    };
  }, []);

  const needle = query.trim().toLowerCase();
  const symbolHits = useMemo(
    () =>
      needle
        ? symbols.filter(
            (item) =>
              item.label.toLowerCase().includes(needle) || item.id.toLowerCase().includes(needle),
          )
        : symbols,
    [symbols, needle],
  );
  const brandHits = useMemo(() => {
    if (!brands) return [];
    const list = needle
      ? brands.filter(
          (item) => item.title.toLowerCase().includes(needle) || item.slug.includes(needle),
        )
      : brands;
    return list.slice(0, BRAND_RESULTS);
  }, [brands, needle]);

  const color = draft.color;
  const set = (next: Omit<HomeIcon, "color">) => setDraft({ ...next, color });

  async function takeFile(file: File | undefined) {
    if (!file) return;
    setImageError(null);
    try {
      const value = await imageToDataUrl(file);
      set({ kind: "image", name: "", value });
    } catch (key) {
      setImageError(typeof key === "string" ? (key as MessageKey) : "home.icon.imageFailed");
    }
  }

  function onDrop(event: DragEvent) {
    event.preventDefault();
    setDragOver(false);
    void takeFile(event.dataTransfer.files[0]);
  }

  const problem = iconProblem(draft);
  const emojiValue = draft.kind === "emoji" ? draft.value : "";
  const letterValue = draft.kind === "letter" ? draft.value : "";

  return (
    <Modal open onClose={onClose} title={t("home.icon.title", { name: title })} variant="xwide">
      <div className={styles.pickTabs} role="tablist">
        {TABS.map((item) => (
          <button
            key={item.kind}
            type="button"
            role="tab"
            aria-selected={tab === item.kind}
            data-on={tab === item.kind || undefined}
            onClick={() => setTab(item.kind)}
          >
            {t(item.key)}
          </button>
        ))}
      </div>

      <div className={styles.pickBody}>
        <div className={styles.pickMain}>
          {tab === "symbol" ? (
            <>
              <input
                className={styles.input}
                value={query}
                placeholder={t("home.icon.searchSymbol")}
                aria-label={t("home.icon.searchSymbol")}
                onChange={(e) => setQuery(e.target.value)}
              />
              {symbols.length === 0 ? (
                <p className={styles.muted}>{t("common.loading")}</p>
              ) : (
                <div className={styles.pickGrid}>
                  {symbolHits.map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      className={styles.pickCell}
                      data-on={(draft.kind === "symbol" && draft.name === item.id) || undefined}
                      aria-pressed={draft.kind === "symbol" && draft.name === item.id}
                      title={item.label}
                      aria-label={item.label}
                      onClick={() => set({ kind: "symbol", name: item.id, value: "" })}
                    >
                      <SymbolGlyph svg={item.svg} />
                    </button>
                  ))}
                </div>
              )}
              {symbols.length > 0 && symbolHits.length === 0 ? (
                <p className={styles.muted}>{t("home.icon.noHits")}</p>
              ) : null}
            </>
          ) : null}

          {tab === "brand" ? (
            <>
              <input
                className={styles.input}
                value={query}
                placeholder={t("home.icon.searchBrand")}
                aria-label={t("home.icon.searchBrand")}
                onChange={(e) => setQuery(e.target.value)}
              />
              {brandError ? (
                <p className={styles.fieldError}>{t("home.icon.brandFailed")}</p>
              ) : !brands ? (
                <p className={styles.muted}>{t("common.loading")}</p>
              ) : (
                <div className={styles.pickGrid}>
                  {brandHits.map((item) => (
                    <button
                      key={item.slug}
                      type="button"
                      className={styles.pickCell}
                      data-on={(draft.kind === "brand" && draft.name === item.slug) || undefined}
                      aria-pressed={draft.kind === "brand" && draft.name === item.slug}
                      title={item.title}
                      aria-label={item.title}
                      onClick={() => set({ kind: "brand", name: item.slug, value: item.path })}
                    >
                      <BrandGlyph path={item.path} />
                    </button>
                  ))}
                </div>
              )}
              {brands && brandHits.length === 0 ? (
                <p className={styles.muted}>{t("home.icon.noHits")}</p>
              ) : null}
              <p className={styles.fieldHint}>{t("home.icon.brandHint")}</p>
            </>
          ) : null}

          {tab === "emoji" ? (
            <>
              <div className={styles.pickGrid}>
                {EMOJIS.map((emoji) => (
                  <button
                    key={emoji}
                    type="button"
                    className={styles.pickCell}
                    data-on={emojiValue === emoji || undefined}
                    aria-pressed={emojiValue === emoji}
                    onClick={() => set({ kind: "emoji", name: "", value: emoji })}
                  >
                    <span className={styles.pickEmoji}>{emoji}</span>
                  </button>
                ))}
              </div>
              <label className={styles.formField}>
                <span className={styles.fieldLabel}>{t("home.icon.ownEmoji")}</span>
                <input
                  className={styles.input}
                  value={emojiValue}
                  placeholder="🙂"
                  data-invalid={
                    (emojiValue && utf8Length(emojiValue) > HOME_LIMITS.emojiBytes) || undefined
                  }
                  onChange={(e) => set({ kind: "emoji", name: "", value: e.target.value.trim() })}
                />
                <span className={styles.fieldHint}>{t("home.icon.ownEmojiHint")}</span>
              </label>
            </>
          ) : null}

          {tab === "image" ? (
            <>
              <div
                className={styles.dropZone}
                data-over={dragOver || undefined}
                onDragOver={(e) => {
                  e.preventDefault();
                  setDragOver(true);
                }}
                onDragLeave={() => setDragOver(false)}
                onDrop={onDrop}
              >
                {UI.upload}
                <span>{t("home.icon.dropImage")}</span>
                <button
                  type="button"
                  className={styles.ghostButton}
                  onClick={() => fileRef.current?.click()}
                >
                  {t("home.icon.chooseFile")}
                </button>
                <input
                  ref={fileRef}
                  type="file"
                  accept={IMAGE_ACCEPT}
                  hidden
                  onChange={(e) => {
                    void takeFile(e.target.files?.[0]);
                    e.target.value = "";
                  }}
                />
              </div>
              {imageError ? <p className={styles.fieldError}>{t(imageError)}</p> : null}
              <p className={styles.fieldHint}>{t("home.icon.imageHint")}</p>
            </>
          ) : null}

          {tab === "letter" ? (
            <label className={styles.formField}>
              <span className={styles.fieldLabel}>{t("home.icon.letterField")}</span>
              <input
                className={styles.input}
                value={letterValue}
                placeholder="AB"
                onChange={(e) =>
                  set({
                    kind: "letter",
                    name: "",
                    value: Array.from(e.target.value).slice(0, 2).join(""),
                  })
                }
              />
              <span className={styles.fieldHint}>{t("home.icon.letterHint")}</span>
            </label>
          ) : null}
        </div>

        <aside className={styles.pickPreview}>
          <span className={styles.fieldLabel}>{t("home.icon.preview")}</span>
          <HomeIconView icon={draft} symbols={symbols} size="lg" />
          <div className={styles.miniTile}>
            <HomeIconView icon={draft} symbols={symbols} size="sm" />
            <div className={styles.tileText}>
              <strong>{title || t("home.entry.untitled")}</strong>
              <span className={styles.tileHost}>{subtitle}</span>
            </div>
          </div>
          <span className={styles.fieldLabel}>{t("home.icon.color")}</span>
          <div className={styles.swatches} role="radiogroup" aria-label={t("home.icon.color")}>
            {HOME_COLORS.map((item: HomeColor) => (
              <button
                key={item}
                type="button"
                role="radio"
                aria-checked={color === item}
                aria-label={t(HOME_COLOR_KEYS[item])}
                title={t(HOME_COLOR_KEYS[item])}
                className={styles.swatch}
                data-color={item}
                data-on={color === item || undefined}
                onClick={() => setDraft({ ...draft, color: item })}
              />
            ))}
          </div>
          {problem ? <p className={styles.fieldError}>{t(problem)}</p> : null}
        </aside>
      </div>

      <div className={styles.dialogActions}>
        <button
          type="button"
          className={styles.linkButton}
          onClick={() => setDraft(defaultIcon(title, color))}
        >
          {t("home.icon.reset")}
        </button>
        <span className={styles.spacer} />
        <button type="button" className={styles.ghostButton} onClick={onClose}>
          {t("home.cancel")}
        </button>
        <button
          type="button"
          className={styles.primaryButton}
          disabled={problem !== null}
          onClick={() => onApply(draft)}
        >
          {t("home.icon.apply")}
        </button>
      </div>
    </Modal>
  );
}
