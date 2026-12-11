// Theme = the `theme` search param when present, else the OS preference. index.html applies
// the same rule before first paint; `useTheme` keeps <html data-theme> in sync afterwards.
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useEffect } from 'react';
import { useMedia } from './media';

export const THEMES = ['light', 'dark'] as const;
export type Theme = (typeof THEMES)[number];

const isTheme = (value: unknown): value is Theme => THEMES.some((t) => t === value);

interface ThemeControl {
  theme: Theme;
  /** Pins the opposite theme in the URL. */
  toggle: () => void;
}

/** The effective theme and a toggle. Must render under the router. */
export function useTheme(): ThemeControl {
  const { theme: param } = useSearch({ strict: false });
  const system: Theme = useMedia('(prefers-color-scheme: dark)', false) ? 'dark' : 'light';
  const navigate = useNavigate();
  const theme = isTheme(param) ? param : system;
  return {
    theme,
    toggle: () =>
      void navigate({
        to: '.',
        search: (prev) => ({ ...prev, theme: theme === 'dark' ? 'light' : 'dark' }),
        replace: true,
        // A theme is a preference, not a place: the reader stays where they are, lines and all.
        hash: true,
        hashScrollIntoView: false,
        resetScroll: false,
      }),
  };
}

/** Mirrors the effective theme onto <html data-theme>. Mount once, at the root. */
export function ThemeSync() {
  const { theme } = useTheme();
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  return null;
}
