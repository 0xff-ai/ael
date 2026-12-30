import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readdir, realpath, rename, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { parseArgs } from 'node:util';
import { gzipSync } from 'node:zlib';
import { loadFullSource } from '../src/ael/source.ts';
import { aelBin, repoRoot } from './engine.ts';

// Keep workspace paths usable as links. Redact other machine paths embedded in prose,
// diagnostics, Git history or source, including temporary revision exports.
const hostPath =
  /(?<![\w/.:@-])\/(?:data\d*|home|tmp|var\/tmp|private\/tmp|Users|root|mnt|workspace|workspaces|github\/workspace)(?=\/|[\s"'\x60]|$)(?:\/[^\s"'\x60<>|,;)}\]]*)?/g;

function sanitize(data, root) {
  if (typeof data === 'string') {
    return data.replaceAll(`${root}/`, '').replaceAll(root, '.').replace(hostPath, '[local path]');
  }
  if (Array.isArray(data)) {
    return data.map((item) => sanitize(item, root));
  }
  if (data === null || typeof data !== 'object') {
    return data;
  }
  return Object.fromEntries(
    Object.entries(data).map(([key, value]) => [sanitize(key, root), sanitize(value, root)]),
  );
}

const repo = repoRoot();
const hasSpec = (root) => existsSync(join(root, '.ael/kcl.mod'));
const entityKey = ({ kind, id }) => `${kind}.${id}`;
/**
 * The workspace file a code binding names: a file binding's path, a symbol binding's file, or
 * `undefined`.
 */
const bindingFile = (ref) => ({ file: ref.path, symbol: ref.file })[ref.kind];
const { values } = parseArgs({
  options: { workspace: { type: 'string', multiple: true }, out: { type: 'string' } },
});
const publicDir = join(repo, 'ui/public');
const out = resolve(values.out ?? join(publicDir, 'demo-data'));
// Export this repository as `self` plus every `--workspace <id>=<root>`.
const roots = new Map([['self', repo]]);
for (const entry of values.workspace ?? []) {
  const [, id, root] = /^([a-z0-9][a-z0-9_-]*)=(.+)$/.exec(entry) ?? [];
  if (!root || !isAbsolute(root) || !hasSpec(root)) {
    throw new Error(`Expected --workspace <id>=<absolute workspace with .ael/kcl.mod>: ${entry}`);
  }
  roots.set(id, root);
}
const workspaces = await Promise.all(
  [...roots].map(async ([id, path]) => [id, await realpath(path)]),
);

// One server per workspace, rooted at it, so each export reads `/api/w/self`.
function startServer(root, stateDir) {
  const child = spawn(
    aelBin(repo),
    ['--root', root, 'serve', '--host', '127.0.0.1', '--port', '0', '--api-only'],
    {
      env: { ...process.env, AEL_NO_DAEMON: '1', XDG_STATE_HOME: stateDir },
      stdio: ['ignore', 'ignore', 'pipe'],
    },
  );
  const stopped = new Promise((done) =>
    child.once('close', (code, signal) => done(signal ?? code)),
  );
  const ready = new Promise((done, reject) => {
    child.once('error', reject);
    child.once('close', (code) => reject(new Error(`ael serve exited (${code})`)));
    const lines = createInterface({ input: child.stderr });
    lines.on('line', (line) => {
      const url = /^ael serve listening on (http:\/\/127\.0\.0\.1:\d+)$/.exec(line)?.[1];
      if (url) {
        done(url);
      } else if (!line.startsWith('  ')) {
        console.error(line);
      }
    });
  });
  return { child, ready, stopped };
}

const totals = { files: 0, raw: 0, gzip: 0 };
async function writeSnapshot(path, value, root) {
  const json = JSON.stringify(sanitize(value, root));
  if (json.search(hostPath) !== -1 || json.includes(root)) {
    throw new Error(`Host path survived sanitization in ${relative(staging, path)}`);
  }
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, json);
  totals.files += 1;
  totals.raw += Buffer.byteLength(json);
  totals.gzip += gzipSync(json).length;
}

async function readJson(url) {
  const response = await fetch(url).catch((cause) => {
    throw new Error(`GET ${url.pathname}${url.search} failed`, { cause });
  });
  if (!response.ok) {
    throw new Error(
      `${url.pathname}${url.search} returned ${response.status}: ${await response.text()}`,
    );
  }
  return response.json();
}

const fileParam = (file) => new URLSearchParams({ file });
/**
 * Every line of `file`, assembled from `/source` slices as the Workbench reads them. The slices
 * must agree with each other, not with `file`: the engine names a symlink by its target.
 */
async function readSource(read, file) {
  const slice = (start, end) =>
    read(`source?${new URLSearchParams({ file, start: String(start), end: String(end) })}`);
  return (await loadFullSource(slice)).lines;
}

async function exportWorkspace(base, id, root) {
  const read = (endpoint) => readJson(new URL(`/api/w/self/${endpoint}`, base));
  const save = (name, value) => writeSnapshot(join(staging, 'w', id, `${name}.json`), value, root);
  const graph = await read('graph');
  if (graph.compile_errors?.length || !graph.matches.length) {
    throw new Error(
      `${id} has no compiled graph: ${graph.compile_errors?.join('\n') ?? 'empty spec'}`,
    );
  }
  await save('graph', graph);
  for (const endpoint of ['map', 'check', 'scan', 'revisions', 'git']) {
    await save(endpoint, await read(endpoint));
  }

  const files = new Set(
    (await readdir(join(root, '.ael'), { recursive: true, withFileTypes: true }))
      .filter((entry) => entry.isFile() && entry.name.endsWith('.k'))
      .map((entry) => relative(root, join(entry.parentPath, entry.name)))
      .filter(
        (file) =>
          !file
            .split('/')
            .slice(1)
            .some((part) => part.startsWith('.')),
      ),
  );
  const entities = {};
  const anchors = new Map();
  for (const [index, { entity, impl_binding }] of graph.matches.entries()) {
    const key = entityKey(entity.key);
    entities[key] = index;
    const encoded = encodeURIComponent(key);
    const context = await read(`context/${encoded}?format=markdown`);
    const essential = await read(`context/${encoded}?scope=essential&snippets=false`);
    await save(`entity/${index}`, {
      context,
      essential: essential.entities.map(({ key: essentialKey }) => entityKey(essentialKey)),
      history: await read(`history/${encoded}`),
    });
    for (const anchor of context.envelope.resolved_anchors) {
      anchors.set(JSON.stringify(anchor), anchor);
      files.add(anchor.file);
    }
    for (const ref of [...(impl_binding?.code ?? []), ...(impl_binding?.verifiers ?? [])]) {
      const file = bindingFile(ref);
      if (file) {
        files.add(file);
      }
    }
  }

  const fileIndex = {};
  for (const file of Array.from(files).sort()) {
    const real = await realpath(join(root, file)).catch((error) => {
      if (error.code !== 'ENOENT') {
        throw error;
      }
    });
    // Keep publication inside the workspace even when an implementation binding names a symlink.
    if (
      !real?.startsWith(`${root}/`) ||
      relative(root, real)
        .split('/')
        .some((part) => part.startsWith('.') && part !== '.ael')
    ) {
      continue;
    }
    const meta = await stat(real);
    const index = Object.keys(fileIndex).length;
    const params = fileParam(file);
    const contract = await read(`contract?${params}`);
    const hasSource = meta.isFile() && meta.size <= 2 * 1024 * 1024;
    fileIndex[file] = { index, hasSource };
    await save(`file/${index}`, { contract });
    if (hasSource) {
      await save(`source/${index}`, await readSource(read, file));
    }
  }
  await save('index', { entities, files: fileIndex });
  await save('anchors', [...anchors.values()]);
  console.log(
    `${id}: ${graph.matches.length} entities, ${Object.values(fileIndex).filter((file) => file.hasSource).length} source files`,
  );
}

await mkdir(dirname(out), { recursive: true });
const stagingParent = dirname(out) === publicDir ? dirname(publicDir) : dirname(out);
const staging = await mkdtemp(join(stagingParent, '.demo-data-'));
// Keep Unix socket paths well under macOS's 104-byte sun_path limit (`tmpdir()` is long on macOS).
const stateBase = process.platform === 'win32' ? tmpdir() : '/tmp';
const state = await mkdtemp(join(stateBase, 'ael-e-'));
try {
  for (const [id, root] of workspaces) {
    const server = startServer(root, state);
    try {
      const base = await server.ready;
      await Promise.race([
        exportWorkspace(base, id, root),
        server.stopped.then((reason) => {
          throw new Error(`ael serve stopped while exporting ${id}: ${reason}`);
        }),
      ]);
    } finally {
      server.child.kill('SIGTERM');
      await server.stopped;
    }
  }
  await writeSnapshot(join(staging, 'workspaces.json'), { workspaces: [...roots.keys()] }, repo);

  if (existsSync(out)) {
    const entries = await readdir(out);
    if (
      entries.length &&
      (!entries.includes('workspaces.json') ||
        entries.some((entry) => entry !== 'workspaces.json' && entry !== 'w'))
    ) {
      throw new Error(`Cannot replace a directory that is not a Pages snapshot: ${out}`);
    }
    await rename(out, join(staging, '.previous'));
  }
  try {
    await rename(staging, out);
  } catch (error) {
    const previous = join(staging, '.previous');
    if (existsSync(previous)) {
      await rename(previous, out);
    }
    throw error;
  }
  await rm(join(out, '.previous'), { recursive: true, force: true });
  console.log(
    `${totals.files} JSON files, ${totals.raw} bytes raw, ${totals.gzip} bytes gzip (individual responses)`,
  );
} finally {
  await rm(state, { recursive: true, force: true });
  await rm(staging, { recursive: true, force: true });
}
