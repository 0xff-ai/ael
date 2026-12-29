import { Link } from '@tanstack/react-router';
import { carried, shellSearch } from '../ael/search';
import { Path } from './Path';
import { useOptionalScope } from './scope';

/** Characters that make a pattern name many files, so it searches instead of opening. */
const GLOB = /[*?[\]{}]/;

/**
 * A workspace file as a link to its edit contract (`/w/$ws/file/<path>`). `path` is an exact path,
 * whatever characters it has (`app/[id]/page.tsx`), unless `pattern` says it may be a glob (a `code`
 * pattern, what a component owns): one with wildcards opens Jump instead, where the files it names
 * can be picked. Plain text outside the shell (inert links, or no workspace at all).
 */
export function FileLink({
  path,
  suffix,
  hash,
  pattern = false,
  className = 't-mono-s',
}: {
  path: string;
  suffix?: string;
  hash?: string;
  pattern?: boolean;
  className?: string;
}) {
  const scope = useOptionalScope();
  const text = <Path className={className} path={path} suffix={suffix} />;
  if (scope === null || scope.links === 'inert') return text;
  const { ws, onJump } = scope;
  const look = 'text-left hover:underline hover:decoration-accent hover:underline-offset-[3px]';
  if (pattern && GLOB.test(path)) {
    if (onJump === undefined) return text;
    const prefix = path.slice(0, path.search(GLOB)).replace(/\/$/, '');
    return (
      <button
        type="button"
        title={`Find files under ${path}`}
        onClick={() => onJump(`/${prefix}`)}
        className={look}
      >
        {text}
      </button>
    );
  }
  return (
    <Link
      to="/w/$ws/file/$"
      params={{ ws, _splat: path }}
      hash={hash}
      search={(prev) => carried(shellSearch.parse(prev))}
      title={hash === undefined ? `Edit contract for ${path}` : `Source of ${path}`}
      className={look}
    >
      {text}
    </Link>
  );
}
