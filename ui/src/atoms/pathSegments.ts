/**
 * A path cut into its wrap units: each segment keeps its trailing `/` (or `::` in a Rust item
 * path), and `suffix` (a `:line-range`) joins the last one, so a path only ever wraps after a
 * separator.
 */
export function pathSegments(path: string, suffix = ''): string[] {
  const segments = path.match(/.*?(?:\/|::)|.+$/g) ?? [];
  const last = segments.length - 1;
  if (suffix === '' || last < 0) {
    return segments;
  }
  return [...segments.slice(0, last), `${segments[last]}${suffix}`];
}
