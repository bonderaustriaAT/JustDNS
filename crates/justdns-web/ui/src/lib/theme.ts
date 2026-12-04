import { useCallback, useEffect, useState } from "react";

export type ThemeChoice = "system" | "light" | "dark";

const KEY = "justdns.theme";

function stored(): ThemeChoice {
  try {
    const value = localStorage.getItem(KEY);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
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
