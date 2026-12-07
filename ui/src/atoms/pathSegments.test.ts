import { describe, expect, it } from 'vitest';
import { pathSegments } from './pathSegments';

describe('pathSegments', () => {
  it.each<[string, string, string | undefined, string[]]>([
    ['one segment', 'Cargo.toml', undefined, ['Cargo.toml']],
    [
      'breaks only after slashes, hyphens stay inside',
      'crates/ael-engine/src/session/reports.rs',
      undefined,
      ['crates/', 'ael-engine/', 'src/', 'session/', 'reports.rs'],
    ],
    [
      'the line range stays with the last segment',
      'crates/ael-kcl/src/compiler.rs',
      ':146-190',
      ['crates/', 'ael-kcl/', 'src/', 'compiler.rs:146-190'],
    ],
    ['a glob', 'crates/ael-cli/**', undefined, ['crates/', 'ael-cli/', '**']],
    ['a trailing slash', 'examples/redis/', undefined, ['examples/', 'redis/']],
    [
      'a Rust item path breaks after ::',
      'crates::ael-kcl::tests::examples',
      undefined,
      ['crates::', 'ael-kcl::', 'tests::', 'examples'],
    ],
    ['a leading slash', '/src/main.rs', ':1', ['/', 'src/', 'main.rs:1']],
  ])('%s', (_name, path, suffix, segments) => {
    expect(pathSegments(path, suffix)).toEqual(segments);
  });
});
