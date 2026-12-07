// Viewport and pointer as React state. The reading view has one breakpoint, Tailwind `lg`
// (1024px): below it the narrow layout (sheets and drawers), at and above it the desktop columns.
import { useSyncExternalStore } from 'react';

const COARSE = '(pointer: coarse)';

export const useMedia = (query: string, server: boolean): boolean =>
  useSyncExternalStore(
    (onChange) => {
      const list = matchMedia(query);
      list.addEventListener('change', onChange);
      return () => list.removeEventListener('change', onChange);
    },
    () => matchMedia(query).matches,
    () => server,
  );

/** A touch screen is the primary pointer: no hover, 40px hit areas. */
export const useCoarse = (): boolean => useMedia(COARSE, false);
