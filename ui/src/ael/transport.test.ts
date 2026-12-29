import { expect, it } from 'vitest';
import type { LiveRequest } from './transport';
import { liveUrlForQuery } from './transport';

const ws = 'my ws/1';
const base = '/api/w/my%20ws%2F1';

it.each<[LiveRequest, string]>([
  [{ kind: 'graph' }, `${base}/graph`],
  [{ kind: 'map' }, `${base}/map`],
  [{ kind: 'scan' }, `${base}/scan`],
  [{ kind: 'revisions' }, `${base}/revisions`],
  [{ kind: 'git' }, `${base}/git`],
  [{ kind: 'check' }, `${base}/check`],
  [{ kind: 'check', strict: false }, `${base}/check`],
  [{ kind: 'check', strict: true, base: 'main~1' }, `${base}/check?strict=true&base=main%7E1`],
  [{ kind: 'history', key: 'operation.push' }, `${base}/history/operation.push`],
  [{ kind: 'context', key: 'component.queue' }, `${base}/context/component.queue`],
  [
    { kind: 'context', key: 'component.queue', scope: 'essential', snippets: false },
    `${base}/context/component.queue?scope=essential&snippets=false`,
  ],
  [
    { kind: 'renderedContext', key: 'component.queue', scope: 'full', snippets: true },
    `${base}/context/component.queue?scope=full&snippets=true&format=markdown`,
  ],
  [
    { kind: 'anchors', keys: ['component.a b', 'flow.c&d'] },
    `${base}/context?snippets=false&key=component.a+b&key=flow.c%26d`,
  ],
  [{ kind: 'diff' }, `${base}/diff`],
  [{ kind: 'diff', a: 'HEAD~1', b: 'worktree' }, `${base}/diff?a=HEAD%7E1&b=worktree`],
  [{ kind: 'renderedDiff', b: 'main' }, `${base}/diff?b=main&format=markdown`],
  [{ kind: 'contract', file: 'src/a b.rs' }, `${base}/contract?file=src%2Fa+b.rs`],
  [
    { kind: 'sourceSlice', file: 'src/q.rs', start: 1, end: 400 },
    `${base}/source?file=src%2Fq.rs&start=1&end=400`,
  ],
])('builds %j', (query, url) => {
  expect(liveUrlForQuery(ws, query)).toBe(url);
});
