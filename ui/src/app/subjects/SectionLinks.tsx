// The inspector's sections by name, over the text that scrolls: each scrolls to where its section
// starts. They are read from what is drawn, so a section has a link exactly while it is there.
import type { RefObject } from 'react';
import { useLayoutEffect, useState } from 'react';

const sectionsIn = (host: HTMLElement) => [
  ...host.querySelectorAll<HTMLElement>('section[data-section]'),
];

/**
 * The names of the sections inside `hostRef`, in order, kept current. Call it where the host is
 * rendered: a child's effects run before the host's ref is set.
 */
export function useSectionNames(hostRef: RefObject<HTMLElement | null>): readonly string[] {
  const [names, setNames] = useState<readonly string[]>([]);
  useLayoutEffect(() => {
    const host = hostRef.current;
    if (host === null) {
      return;
    }
    const read = () => {
      const next = sectionsIn(host).map((section) => section.dataset.section ?? '');
      setNames((shown) => (shown.join('\n') === next.join('\n') ? shown : next));
    };
    read();
    const observer = new MutationObserver(read);
    observer.observe(host, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [hostRef]);
  return names;
}

/** `names`: those of the sections inside `hostRef`. */
export function SectionLinks({
  hostRef,
  names,
}: {
  hostRef: RefObject<HTMLElement | null>;
  names: readonly string[];
}) {
  const jumpTo = (name: string) => {
    const host = hostRef.current;
    if (host !== null) {
      sectionsIn(host)
        .find((section) => section.dataset.section === name)
        ?.scrollIntoView({ block: 'start', behavior: 'instant' });
    }
  };
  return (
    <nav
      aria-label="Sections"
      className="flex min-h-[33px] shrink-0 flex-wrap items-center gap-x-3.5 gap-y-1 border-resting border-b px-5 py-1.5 pointer-coarse:gap-x-5"
    >
      {names.map((name) => (
        <button
          key={name}
          type="button"
          onClick={() => jumpTo(name)}
          className="touch-hit t-label text-secondary hover:text-ink"
        >
          {name}
        </button>
      ))}
    </nav>
  );
}
