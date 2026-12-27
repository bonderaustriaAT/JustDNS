import { useCallback, useEffect, useState } from "react";

export type ThemeChoice = "system" | "light" | "dark";

/** Theme ids; each one ships a token block in styles/themes. */
export type SkinId = "horizont" | "nacht" | "bernstein" | "kontrast";

export type SkinInfo = {
  id: SkinId;
  /** i18n key for the name shown in the picker. */
  labelKey: string;
  /** Picker swatch: background, surface, signal. */
  swatch: { light: [string, string, string]; dark: [string, string, string] };
};

export const SKINS: readonly SkinInfo[] = [
  {
    id: "horizont",
    labelKey: "theme.skin.horizont",
    swatch: {
      light: ["#e3ece7", "#ffffff", "#177a59"],
      dark: ["#071513", "#102826", "#4cc193"],
    },
  },
  {
    id: "nacht",
    labelKey: "theme.skin.nacht",
    swatch: {
      light: ["#eceef1", "#ffffff", "#3f6ea8"],
      dark: ["#0c0f13", "#171c22", "#6ea8e0"],
    },
  },
  {
    id: "bernstein",
    labelKey: "theme.skin.bernstein",
    swatch: {
      light: ["#f4ece0", "#fffdf9", "#9a5b14"],
      dark: ["#161108", "#241a0d", "#e0a63c"],
    },
  },
  {
    id: "kontrast",
    labelKey: "theme.skin.kontrast",
    swatch: {
      light: ["#ffffff", "#ffffff", "#0b4f36"],
      dark: ["#000000", "#0b0b0b", "#5fe0ab"],
    },
  },
] as const;

const DEFAULT_SKIN: SkinId = "horizont";

const KEY = "justdns.theme";
const SKIN_KEY = "justdns.skin";

function stored(): ThemeChoice {
  try {
    const value = localStorage.getItem(KEY);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

function storedSkin(): SkinId {
  try {
    const value = localStorage.getItem(SKIN_KEY);
    return SKINS.some((s) => s.id === value) ? (value as SkinId) : DEFAULT_SKIN;
  } catch {
    return DEFAULT_SKIN;
  }
}

function systemDark(): boolean {
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
}

/** Sets data-theme on <html>; "system" removes it so the media query decides. */
export function applyTheme(choice: ThemeChoice = stored()): void {
  const root = document.documentElement;
  if (choice === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", choice);
}

/** Sets data-skin on <html>; the default theme needs no attribute. */
export function applySkin(skin: SkinId = storedSkin()): void {
  const root = document.documentElement;
  if (skin === DEFAULT_SKIN) root.removeAttribute("data-skin");
  else root.setAttribute("data-skin", skin);
}

/** Current theme choice plus the resolved light/dark look, with a toggle. */
export function useTheme() {
  const [choice, setChoice] = useState<ThemeChoice>(stored);
  const [dark, setDark] = useState(() => (choice === "system" ? systemDark() : choice === "dark"));

  useEffect(() => {
    applyTheme(choice);
    if (choice !== "system") {
      setDark(choice === "dark");
      return;
    }
    const media = window.matchMedia?.("(prefers-color-scheme: dark)");
    setDark(media?.matches ?? false);
    if (!media) return;
    const onChange = (event: MediaQueryListEvent) => setDark(event.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [choice]);

  const set = useCallback((next: ThemeChoice) => {
    try {
      if (next === "system") localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, next);
    } catch {
      /* private mode: choice lasts for this tab only */
    }
    setChoice(next);
  }, []);

  const toggle = useCallback(() => set(dark ? "light" : "dark"), [dark, set]);

  return { choice, dark, set, toggle };
}

/** Selected theme plus a setter; applies at once and remembers the choice. */
export function useSkin() {
  const [skin, setSkinState] = useState<SkinId>(storedSkin);

  useEffect(() => {
    applySkin(skin);
  }, [skin]);

  const setSkin = useCallback((next: SkinId) => {
    try {
      if (next === DEFAULT_SKIN) localStorage.removeItem(SKIN_KEY);
      else localStorage.setItem(SKIN_KEY, next);
    } catch {
      /* private mode: choice lasts for this tab only */
    }
    setSkinState(next);
  }, []);

  return { skin, skins: SKINS, setSkin };
}
