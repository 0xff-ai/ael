// The one promise cache every Workbench backend reads through. A leaf module, so `chunks.ts` and
// `wasm.ts` can both use it without importing each other.

/** Entries a cache keeps by default before evicting the least recently used. */
const DEFAULT_MAX_ENTRIES = 64;

/**
 * Share in-flight reads and validated results, keeping at most `max` keys (least recently used
 * evicted first). A failed or missing chunk can become available on the next request, so neither
 * rejections nor `undefined` results stay in the cache.
 */
export function cached<T, Key = void>(
  load: (key: Key) => Promise<T>,
  max = DEFAULT_MAX_ENTRIES,
): (key: Key) => Promise<T> {
  const cache = new Map<Key, Promise<T>>();
  // A settled read only evicts itself: an entry evicted and reloaded meanwhile is a newer read.
  const forget = (key: Key, pending: Promise<T>) => {
    if (cache.get(key) === pending) {
      cache.delete(key);
    }
  };
  return (key: Key): Promise<T> => {
    const existing = cache.get(key);
    if (existing !== undefined) {
      cache.delete(key);
      cache.set(key, existing);
      return existing;
    }
    const pending: Promise<T> = load(key).then(
      (value) => {
        if (value === undefined) {
          forget(key, pending);
        }
        return value;
      },
      (error: unknown) => {
        forget(key, pending);
        throw error;
      },
    );
    cache.set(key, pending);
    for (const oldest of cache.keys()) {
      if (cache.size <= Math.max(1, max)) {
        break;
      }
      cache.delete(oldest);
    }
    return pending;
  };
}
