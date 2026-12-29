import { MoonIcon, SunIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { useTheme } from './theme';

/** Sun/moon icon button that pins the other theme in the URL. Colour comes from `className`. */
export function ThemeToggle({ className }: { className?: string }) {
  const { theme, toggle } = useTheme();
  const next = theme === 'dark' ? 'light' : 'dark';
  return (
    <button
      type="button"
      onClick={toggle}
      aria-label={`Switch to ${next} theme`}
      className={clsx(
        'inline-flex size-6 items-center justify-center',
        className ?? 'text-secondary',
      )}
    >
      {theme === 'dark' ? <SunIcon size={16} aria-hidden /> : <MoonIcon size={16} aria-hidden />}
    </button>
  );
}
