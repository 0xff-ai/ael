// Drives the real `ael` engine into states no checked-in workspace shows (diagnostics,
// waivers, locks, breaking diffs, drift) and saves its JSON as fixtures. Every scenario
// starts from a fresh Git-committed scratch copy of the redis fixture spec; nothing here writes
// or edits JSON by hand. The script exits non-zero when any scenario's expectation fails.
//
// Run from ui/: bun run scenarios (AEL_BIN names the engine binary when the repo has no build).

import { execFileSync } from 'node:child_process';
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { aelBin, engineJson, fixtureSpec, repoRoot, runAel } from './engine.ts';
import { fixtureName } from './fixture-name.ts';

type Edit =
  | { op: 'write'; file: string; text: string }
  | { op: 'append'; file: string; text: string }
  /** `from` must occur exactly once in `file`. */
  | { op: 'replace'; file: string; from: string; to: string }
  /** Removes the top-level KCL block that starts with the line `header` and ends at the next column-0 `}`, plus the separator line after it. */
  | { op: 'dropBlock'; file: string; header: string };

type Step =
  | Edit
  | { op: 'commit'; message: string }
  /** Runs the engine for its effect on the workspace (`ael lock`); a non-zero exit fails the scenario. */
  | { op: 'run'; args: readonly string[] }
  /**
   * Writes `<name>.json`; `args` exclude `--root`, which the bridge supplies. `select` keeps one
   * part of the output, such as the one item of a batch.
   */
  | { op: 'capture'; name: string; args: readonly string[]; select?: (json: Json) => Json };

// Captured JSON is the engine's contract, read here only by the expectation predicates.
// biome-ignore lint/suspicious/noExplicitAny: predicates probe engine JSON ad hoc.
type Json = any;
type Captures = Record<string, Json>;

interface Scenario {
  name: string;
  intent: string;
  steps: Step[];
  /** Returns one message per unmet expectation, empty when the engine produced the state. */
  expect: (out: Captures) => string[];
}

/** Scenarios edit `.ael/` as an architect would, so the check accepts the change. */
const check = { op: 'capture', name: 'check', args: ['check', '--yes', '--json'] } as const;
const readonlyCheck = { op: 'capture', name: 'check', args: ['check', '--json'] } as const;
/** Every scenario ends with this, so its captures resolve refs against the scenario's own graph. */
const graph: Step = { op: 'capture', name: 'graph', args: ['inspect', '--all', '--json'] };
const lock = { op: 'run', args: ['lock'] } as const;
const history = (key: string): Step => ({
  op: 'capture',
  name: `history-${fixtureName(key)}`,
  args: ['history', key, '--json'],
  select: (batch) => batch.items[0].history,
});
const context = (key: string): Step => ({
  op: 'capture',
  name: `context-${fixtureName(key)}`,
  args: ['inspect', key, '--max-tokens', '0', '--snippets', '--json'],
});

const rules = (report: Json): string[] => (report.diagnostics ?? []).map((d: Json) => d.rule);

/** Unmet-expectation messages for each `wanted` item absent from `got`. */
function missing(label: string, got: readonly string[], wanted: readonly string[]): string[] {
  return wanted
    .filter((w) => !got.includes(w))
    .map((w) => `${label} lacks ${w} (got [${got.join(', ')}])`);
}

function wantStatus(report: Json, status: string): string[] {
  return report.status === status ? [] : [`check.status is ${report.status}, want ${status}`];
}

const wantRules = (o: Captures, wanted: readonly string[]): string[] =>
  missing('check.diagnostics', rules(o.check), wanted);

const KEY_WRITE_CMD = 'operation.command_table::key_write_cmd';

/** Owned by command_table; anchors KEY_WRITE_CMD (`call`, `processCommand`) and holds the `propagate` label. */
const SERVER_C = `int processCommand(int argc) {
    return argc;
}

void call(int flags) {
    /* @ael-label propagate */
    (void)flags;
}
`;

/** Gives command_table its source territory, so key_write_cmd's `server::*` anchors resolve. */
const serverSources: Step[] = [
  { op: 'write', file: 'src/server.c', text: SERVER_C },
  {
    op: 'write',
    file: '.ael/ownership.k',
    text: 'import ael.impl\nimport ael.ref\n\nimpl.Bind(ref.component("command_table")) {\n    owns = [impl.glob("src/server.c")]\n}\n',
  },
];

/** networking gains a uses edge to keyspace, which it forbids. */
const networkingUsesKeyspace: Edit = {
  op: 'replace',
  file: '.ael/arch.k',
  from: 'uses = [ref.component("command_table")]',
  to: 'uses = [ref.component("command_table"), ref.component("keyspace")]',
};

const SCENARIOS: Scenario[] = [
  {
    name: 'forbidden-dep',
    intent: 'networking gains a uses edge to keyspace, which it forbids',
    steps: [networkingUsesKeyspace, check],
    expect: (o) => wantRules(o, ['arch/forbidden-dep']),
  },
  {
    name: 'undeclared-call',
    intent: 'bgsave (rdb) calls psync (replication) though rdb does not use replication',
    steps: [
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: 'ext.RedisCommand(ref.component("rdb"), "bgsave_cmd") {\n',
        to: 'ext.RedisCommand(ref.component("rdb"), "bgsave_cmd") {\n    calls = [ref.component("replication").operation("psync_cmd")]\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['arch/undeclared-call']),
  },
  {
    name: 'state-access',
    intent: 'a networking operation reads and writes an owner_only state of command_table',
    steps: [
      {
        op: 'append',
        file: '.ael/arch.k',
        text: `
ael.State(ref.component("command_table"), "lazyfree_queue") {
    form = "log"
    title = "Lazyfree queue"
    statement = "Objects queued for background freeing."
}

ael.Operation(ref.component("networking"), "client_kill") {
    title = "Client kill"
    statement = "Disconnect a client and hand its buffers to lazy free."
    reads = [ref.component("command_table").state("lazyfree_queue")]
    writes = [ref.component("command_table").state("lazyfree_queue")]
}
`,
      },
      check,
    ],
    expect: (o) => wantRules(o, ['arch/state-access']),
  },
  {
    name: 'orphan-requirement',
    intent: 'a requirement nothing satisfies (warning only)',
    steps: [
      {
        op: 'append',
        file: '.ael/intent.k',
        text: '\nael.Requirement("tls_everywhere") {\n    title = "TLS everywhere"\n    statement = "All client and replica links are TLS-encrypted."\n}\n',
      },
      check,
    ],
    expect: (o) => [
      ...wantRules(o, ['lint/orphan-requirement']),
      ...wantStatus(o.check, 'evaluated'),
    ],
  },
  {
    name: 'challenged-assumption',
    intent: 'an assumption is challenged with no change motivated by it (warning only)',
    steps: [
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: 'ael.Assumption("everysec_fsync_within_2s") {\n',
        to: 'ael.Assumption("everysec_fsync_within_2s") {\n    status = "challenged"\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['lint/challenged-assumption']),
  },
  {
    name: 'active-change',
    intent:
      'a change deprecates rdb, waives a real forbidden-dep and declares a waiver that matches nothing',
    steps: [
      networkingUsesKeyspace,
      {
        op: 'write',
        file: '.ael/changes/split_io.k',
        text: `import ael.change
import ael.ref

change.Change("split_io") {
    title = "Split I/O"
    statement = "Move RDB serialization off the fork path"
    rationale = "Fork latency on large hosts breaks the sub-millisecond hot path"
    base = "main"
    motivated_by = [ref.assumption("cow_memory_headroom")]
    deprecates = [ref.component("rdb")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("networking")]
            reason = "I/O threads read keyspace directly until the split lands"
        }
        change.Waiver {
            rule = "lint/orphan-requirement"
            scope = [ref.requirement("sub_ms_hot_path")]
            reason = "Kept while the requirement is re-homed"
        }
    ]
}
`,
      },
      check,
      history('component.rdb'),
    ],
    expect: (o) => [
      ...missing(
        'check.waived',
        (o.check.waived ?? []).map((w: Json) => w.diagnostic.rule),
        ['arch/forbidden-dep'],
      ),
      ...missing(
        'check.unused_waivers',
        (o.check.unused_waivers ?? []).map((w: Json) => String(w.rule)),
        ['lint/orphan-requirement'],
      ),
      ...missing(
        'check.active_changes',
        (o.check.active_changes ?? []).map((c: Json) => c.id),
        ['change.split_io'],
      ),
      ...missing(
        'history.active_changes',
        (o['history-component.rdb'].active_changes ?? []).map((c: Json) => c.id),
        ['change.split_io'],
      ),
    ],
  },
  {
    name: 'deprecated-caller',
    intent: 'a change deprecates keyspace and a new component starts using it',
    steps: [
      {
        op: 'write',
        file: '.ael/changes/deprecate_keyspace.k',
        text: `import ael.change
import ael.ref

change.Change("deprecate_keyspace") {
    title = "Deprecate keyspace"
    statement = "Deprecate keyspace while its encoding API is reworked"
    rationale = "New callers would pin the old encoding API"
    deprecates = [ref.component("keyspace")]
}
`,
      },
      {
        op: 'append',
        file: '.ael/arch.k',
        text: '\nael.Component("cluster_bus") {\n    title = "Cluster bus"\n    statement = "Cluster gossip and slot migration."\n    uses = [ref.component("keyspace")]\n}\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['arch/deprecated-caller']),
  },
  {
    name: 'readonly-spec',
    intent: 'an uncommitted spec edit that nobody accepted',
    steps: [
      { op: 'replace', file: '.ael/arch.k', from: 'mechanism = "wire"', to: 'mechanism = "api"' },
      readonlyCheck,
    ],
    expect: (o) => wantRules(o, ['model/readonly-spec']),
  },
  {
    name: 'readonly-blocked',
    intent: 'an unaccepted spec edit that breaks kcl.mod blocks the check outright',
    steps: [
      { op: 'replace', file: '.ael/kcl.mod', from: '[package]', to: '[package' },
      readonlyCheck,
      // Restored so the closing graph capture can load the spec.
      { op: 'replace', file: '.ael/kcl.mod', from: '[package\n', to: '[package]\n' },
    ],
    expect: (o) => [
      ...wantStatus(o.check, 'readonly_spec_blocked'),
      ...wantRules(o, ['model/readonly-spec']),
    ],
  },
  {
    name: 'diff-breaking',
    intent:
      "add a requirement, remove an assumption, rename a flow by alias, amend an operation's errors",
    steps: [
      {
        op: 'append',
        file: '.ael/intent.k',
        text: '\nael.Requirement("bounded_replica_lag") {\n    title = "Bounded replica lag"\n    statement = "Replica lag stays under one second at steady state."\n}\n',
      },
      {
        op: 'dropBlock',
        file: '.ael/behavior.k',
        header: 'ael.Assumption("everysec_fsync_within_2s") {',
      },
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: 'ael.Flow("before_sleep") {\n',
        to: 'ael.Flow("before_sleep_hook") {\n    aliases = ["before_sleep"]\n',
      },
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: 'OOM = "reject write when maxmemory exceeded and policy is noeviction"',
        to: 'OOM = "reject write when maxmemory exceeded under any policy that cannot evict"',
      },
      { op: 'capture', name: 'diff-worktree', args: ['diff', '--base', 'HEAD', '--json'] },
      { op: 'commit', message: 'evolve redis spec' },
      { op: 'capture', name: 'diff-commits', args: ['diff', '--base', 'HEAD~1', 'HEAD', '--json'] },
      check,
    ],
    expect: (o) =>
      ['diff-worktree', 'diff-commits'].flatMap((d) => [
        ...missing(
          `${d}.changes`,
          o[d].changes.map((c: Json) => c.change),
          ['added', 'removed', 'renamed_entity', 'amended'],
        ),
        ...missing(
          `${d}.breaking_changes`,
          (o[d].breaking_changes ?? []).map((b: Json) => b.kind),
          ['entity_removed', 'field_changed'],
        ),
      ]),
  },
  {
    name: 'security-taint',
    intent:
      'security pack on; untrusted RESP input reaches privileged rdb and launders into trusted keyspace',
    steps: [
      {
        op: 'replace',
        file: '.ael/kcl.mod',
        from: 'ael = { path = ".gen/ael" }\n',
        to: 'ael = { path = ".gen/ael" }\npacks = { path = ".gen/packs" }\n\n[ael]\npacks = ["security"]\n',
      },
      {
        op: 'write',
        file: '.ael/security.k',
        text: `import packs.security as security
import ael.ref

security.Bind(ref.interface("resp3")) {
    integrity = "untrusted"
}

security.Bind(ref.component("rdb")) {
    privilege = "privileged"
}

security.Bind(ref.component("keyspace").state("keyspace")) {
    integrity = "trusted"
}
`,
      },
      check,
    ],
    expect: (o) => wantRules(o, ['security/taint']),
  },
  {
    name: 'drift',
    intent:
      'C sources: one owned, one unowned; one anchor resolves clean, one dirty, others broken',
    steps: [
      ...serverSources,
      { op: 'write', file: 'src/cluster.c', text: 'int clusterCron(void) {\n    return 0;\n}\n' },
      { op: 'commit', message: 'add server sources' },
      {
        op: 'replace',
        file: 'src/server.c',
        from: 'int processCommand(int argc) {\n    return argc;\n',
        to: 'int processCommand(int argc, int flags) {\n    return argc + flags;\n',
      },
      check,
      context(KEY_WRITE_CMD),
    ],
    expect: (o) => {
      const anchors = o[`context-${fixtureName(KEY_WRITE_CMD)}`].resolved_anchors ?? [];
      return [
        ...wantRules(o, ['bind/unowned-file', 'bind/broken-anchor', 'drift/signature-changed']),
        ...(anchors.some((a: Json) => a.dirty) ? [] : ['context has no dirty resolved anchor']),
        ...(anchors.some((a: Json) => !a.dirty) ? [] : ['context has no clean resolved anchor']),
      ];
    },
  },
  {
    name: 'diff-drift',
    intent:
      'a code-only commit changes the signature of an anchored function; the spec is untouched',
    steps: [
      ...serverSources,
      { op: 'commit', message: 'add server sources' },
      {
        op: 'replace',
        file: 'src/server.c',
        from: 'int processCommand(int argc) {\n    return argc;\n',
        to: 'int processCommand(int argc, int flags) {\n    return argc + flags;\n',
      },
      { op: 'commit', message: 'take command flags' },
      { op: 'capture', name: 'diff-commits', args: ['diff', '--base', 'HEAD~1', 'HEAD', '--json'] },
    ],
    expect: (o) => {
      const diff = o['diff-commits'];
      return [
        ...(diff.changes.length === 0 ? [] : [`diff.changes not empty: ${diff.changes.length}`]),
        ...missing(
          'diff.drift_findings',
          diff.drift_findings.map((d: Json) => d.rule),
          ['drift/signature-changed'],
        ),
        ...missing(
          'diff.breaking_changes',
          (diff.breaking_changes ?? []).map((b: Json) => b.kind),
          ['drift'],
        ),
      ];
    },
  },
  {
    name: 'flow-on-error',
    intent: 'a pipeline flow whose first step names an on_error handler',
    steps: [
      {
        op: 'append',
        file: '.ael/behavior.k',
        text: `
ael.Flow("bgsave_snapshot") {
    mode = "pipeline"
    title = "BGSAVE snapshot"
    statement = "Background RDB snapshot: fork a child, serialize the keyspace, swap the file in."
    trigger = ref.component("rdb").operation("bgsave_cmd")
    steps = [
        ael.Step(ref.component("rdb").operation("bgsave_cmd")) { on_error = ref.flow("server_cron") }
        "child serializes the keyspace to a temporary RDB file"
        "atomic rename of the temporary RDB over the previous snapshot"
    ]
}
`,
      },
      check,
    ],
    expect: (o) => {
      const flow = o.graph.matches.find(
        (d: Json) => d.entity.key.kind === 'flow' && d.entity.key.id === 'bgsave_snapshot',
      );
      const steps: Json[] = flow?.entity.body.Flow.steps ?? [];
      return [
        ...wantStatus(o.check, 'evaluated'),
        ...(steps.some((s) => typeof s === 'object' && s !== null && 'on_error' in s && s.on_error)
          ? []
          : ['flow.bgsave_snapshot has no on_error step']),
      ];
    },
  },
  {
    name: 'needs-lock',
    intent:
      "an architect locks key_write_cmd's anchors, then binds the `propagate` label without relocking",
    steps: [
      ...serverSources,
      // Provide stub definitions for the remaining Redis example code and verifier anchors so `ael lock`
      // preflight sees a sound workspace before locking.
      { op: 'write', file: 'src/multi.c', text: 'void execCommand(void) {}\n' },
      {
        op: 'write',
        file: 'src/rdb.c',
        text: 'void bgsaveCommand(void) {}\nvoid rdbSaveBackground(void) {}\n',
      },
      {
        op: 'write',
        file: 'src/replication.c',
        text: 'void syncCommand(void) {}\nvoid masterTryPartialResynchronization(void) {}\n',
      },
      { op: 'write', file: 'tests/expire.c', text: 'void test_no_expired_key_visible(void) {}\n' },
      {
        op: 'write',
        file: 'tests/replication.c',
        text: 'void test_deterministic_propagation(void) {}\n',
      },
      { op: 'write', file: 'tests/aofrw.c', text: 'void test_aof_rewrite_propagation(void) {}\n' },
      {
        op: 'write',
        file: 'tests/tracking.c',
        text: 'void test_io_threads_no_keyspace_access(void) {}\n',
      },
      { op: 'write', file: 'tests/multi.c', text: 'void test_watched_key_aborts_exec(void) {}\n' },
      { op: 'write', file: 'tests/aof.c', text: 'void test_aof_always_durable(void) {}\n' },
      // The engine indexes tracked sources only, so the lock sees server.c once it is committed.
      { op: 'commit', message: 'add server sources' },
      lock,
      { op: 'commit', message: 'lock anchors' },
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: '        impl.symbol("server::processCommand")\n',
        to: '        impl.symbol("server::processCommand")\n        impl.label("propagate")\n',
      },
      check,
    ],
    // The new label is the only binding missing from the lock, so no other anchor may need a
    // lock: that proves the lock recorded the anchors it was given.
    expect: (o) => [
      ...wantRules(o, ['drift/needs-lock']),
      ...(o.check.diagnostics ?? [])
        .filter((d: Json) => d.rule === 'drift/needs-lock' && !d.message.includes('propagate'))
        .map((d: Json) => `locked anchor flagged: ${d.message}`),
    ],
  },
  {
    name: 'label-modified',
    intent: 'key_write_cmd binds the `propagate` label in call(); the labeled section is edited',
    steps: [
      ...serverSources,
      {
        op: 'replace',
        file: '.ael/behavior.k',
        from: '        impl.symbol("server::processCommand")\n',
        to: '        impl.symbol("server::processCommand")\n        impl.label("propagate")\n',
      },
      { op: 'commit', message: 'add server sources and label propagation' },
      {
        op: 'replace',
        file: 'src/server.c',
        from: '    (void)flags;\n',
        to: '    if (flags) return;\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['drift/label-modified']),
  },
  {
    name: 'verifier-modified',
    intent: 'aof_always_durable is verified by a locked test file; the test is then weakened',
    steps: [
      {
        op: 'write',
        file: 'tests/integration/aof.tcl',
        text: 'test {AOF fsync always} {\n    assert_equal [r config get appendfsync] {appendfsync always}\n}\n',
      },
      {
        op: 'replace',
        file: '.ael/intent.k',
        from: 'verified_by = [impl.symbol("aof::test_aof_always_durable")]',
        to: 'verified_by = [impl.file("tests/integration/aof.tcl")]',
      },
      lock,
      { op: 'commit', message: 'bind the aof durability verifier and lock it' },
      {
        op: 'replace',
        file: 'tests/integration/aof.tcl',
        from: '    assert_equal [r config get appendfsync] {appendfsync always}\n',
        to: '    # flaky on CI\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['drift/verifier-modified']),
  },
  {
    name: 'unverified-measure',
    intent: 'sub_ms_hot_path bounds a latency measure that no verifier covers (warning only)',
    steps: [
      {
        op: 'append',
        file: '.ael/intent.k',
        text: `
ael.Measure("command_latency_p99") {
    title = "Command latency p99"
    statement = "99th-percentile server-side latency of single-key commands."
    scope = [ref.component("command_table")]
    unit = "ms"
}
`,
      },
      {
        op: 'replace',
        file: '.ael/intent.k',
        from: 'statement = "Single-key memory-resident reads and writes complete in sub-millisecond latency."\n',
        to: 'statement = "Single-key memory-resident reads and writes complete in sub-millisecond latency."\n    bounds = [ael.Bound { measure = ref.measure("command_latency_p99"), op = "<", limit = 1 }]\n',
      },
      check,
    ],
    expect: (o) => [
      ...wantRules(o, ['lint/unverified-measure']),
      ...wantStatus(o.check, 'evaluated'),
    ],
  },
  {
    name: 'duplicate-id',
    intent: 'a second requirement is declared under an existing id',
    steps: [
      {
        op: 'append',
        file: '.ael/intent.k',
        text: '\nael.Requirement("atomic_commands") {\n    title = "Atomic commands"\n    statement = "Lua scripts execute atomically with respect to other clients."\n}\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['model/duplicate-id']),
  },
  {
    name: 'invalid-bind',
    intent: 'the external os_kernel component claims repository files',
    steps: [
      {
        op: 'write',
        file: '.ael/ownership.k',
        text: 'import ael.impl\nimport ael.ref\n\nimpl.Bind(ref.component("os_kernel")) {\n    owns = [impl.glob("src/kernel/**")]\n}\n',
      },
      check,
    ],
    expect: (o) => wantRules(o, ['model/invalid-bind']),
  },
  {
    name: 'invalid-waiver',
    intent: 'a change tries to waive arch/deprecated-caller, which is not waivable',
    steps: [
      {
        op: 'write',
        file: '.ael/changes/rework_keyspace.k',
        text: `import ael.change
import ael.ref

change.Change("rework_keyspace") {
    title = "Rework keyspace"
    statement = "Rework keyspace encodings"
    rationale = "Listpack limits block large hashes"
    deprecates = [ref.component("keyspace")]
    waivers = [
        change.Waiver {
            rule = "arch/deprecated-caller"
            scope = [ref.component("replication")]
            reason = "Replication keeps reading keyspace during the rework"
        }
    ]
}
`,
      },
      check,
    ],
    expect: (o) => wantRules(o, ['model/invalid-waiver']),
  },
];

// --- Harness ---

const REPO_ROOT = repoRoot();
const FIXTURE = fixtureSpec(REPO_ROOT, 'redis');

// Commits must hash identically on every machine and run, and the engine's own git calls
// (history provenance, diff, readonly-spec) inherit this environment through the bridge.
Object.assign(process.env, {
  GIT_CONFIG_GLOBAL: '/dev/null',
  GIT_CONFIG_NOSYSTEM: '1',
  GIT_AUTHOR_NAME: 'AEL Scenarios',
  GIT_AUTHOR_EMAIL: 'scenarios@ael.local',
  GIT_COMMITTER_NAME: 'AEL Scenarios',
  GIT_COMMITTER_EMAIL: 'scenarios@ael.local',
});

/** Commit n (0-based) is dated n minutes after a fixed epoch so history order is stable. */
function git(root: string, args: string[], commitIndex = 0): void {
  const date = new Date(Date.UTC(2026, 0, 1, 0, commitIndex)).toISOString();
  execFileSync('git', args, {
    cwd: root,
    stdio: 'pipe',
    env: { ...process.env, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date },
  });
}

function applyEdit(root: string, edit: Edit): void {
  const path = join(root, edit.file);
  switch (edit.op) {
    case 'write':
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, edit.text);
      return;
    case 'append':
      writeFileSync(path, readFileSync(path, 'utf8') + edit.text);
      return;
    case 'replace': {
      const text = readFileSync(path, 'utf8');
      const count = text.split(edit.from).length - 1;
      if (count !== 1)
        throw new Error(
          `replace in ${edit.file}: ${JSON.stringify(edit.from)} occurs ${count} times`,
        );
      writeFileSync(
        path,
        text.replace(edit.from, () => edit.to),
      );
      return;
    }
    case 'dropBlock': {
      const lines = readFileSync(path, 'utf8').split('\n');
      const start = lines.indexOf(edit.header);
      const end = lines.indexOf('}', start);
      if (start < 0 || end < 0)
        throw new Error(`dropBlock in ${edit.file}: no block ${JSON.stringify(edit.header)}`);
      lines.splice(start, end - start + 2);
      writeFileSync(path, lines.join('\n'));
      return;
    }
  }
}

/** Scratch copy of the example, committed on `main`. */
function scratchWorkspace(): string {
  const root = join(realpathSync(mkdtempSync(join(tmpdir(), 'ael-scenario-'))), 'redis');
  cpSync(FIXTURE, root, { recursive: true, filter: (src) => !src.includes('/.ael/.gen') });
  git(root, ['init', '-q', '-b', 'main']);
  git(root, ['add', '-A']);
  git(root, ['commit', '-qm', 'redis example']);
  return root;
}

/** Strings that would make a fixture machine- or run-specific. */
function leaks(text: string, root: string): string[] {
  return [root, dirname(root), realpathSync(tmpdir()), tmpdir(), homedir(), '/private/'].filter(
    (s) => text.includes(s),
  );
}

export interface Outcome {
  name: string;
  failures: string[];
  emitted: string;
}

/** What the engine emitted, for the summary: check status and rules, diff change kinds. */
function emitted(out: Captures): string {
  return Object.entries(out)
    .flatMap(([name, json]) => {
      if (name === 'check') {
        const waivers =
          json.waived?.length || json.unused_waivers?.length
            ? ` waived=${json.waived?.length ?? 0} unused_waivers=${json.unused_waivers?.length ?? 0}`
            : '';
        return [`${name} ${json.status} [${[...new Set(rules(json))].join(', ')}]${waivers}`];
      }
      if (name.startsWith('diff')) {
        const kinds = [
          ...new Set([
            ...(json.changes ?? []).map((c: Json) => c.change),
            ...(json.breaking_changes ?? []).map((b: Json) => b.kind),
          ]),
        ];
        return [`${name} [${kinds.join(', ')}]`];
      }
      return [];
    })
    .join('; ');
}

/** Never rejects: a failed edit, git call or predicate becomes a failure line for this scenario. */
async function runScenario(s: Scenario, outRoot: string): Promise<Outcome> {
  const root = scratchWorkspace();
  const outDir = join(outRoot, s.name);
  mkdirSync(outDir, { recursive: true });
  const out: Captures = {};
  const failures: string[] = [];
  try {
    let commits = 1;
    for (const step of [...s.steps, graph]) {
      if (step.op === 'commit') {
        git(root, ['add', '-A'], commits);
        git(root, ['commit', '-qm', step.message], commits++);
      } else if (step.op === 'run') {
        const res = await runAel(root, step.args);
        if (res.code !== 0)
          failures.push(`ael ${step.args.join(' ')} exited ${res.code}: ${res.stderr.trim()}`);
      } else if (step.op === 'capture') {
        const res = await runAel(root, step.args);
        let json: Json;
        try {
          json = engineJson(res.stdout, root) as Json;
          if (step.select !== undefined) json = step.select(json);
        } catch {
          failures.push(
            `${step.name}: ael ${step.args.join(' ')} exited ${res.code} without JSON: ${res.stderr.trim() || res.stdout.trim()}`,
          );
          continue;
        }
        const text = `${JSON.stringify(json, null, 2)}\n`;
        for (const leak of leaks(text, root))
          failures.push(`${step.name}.json still contains ${leak}`);
        writeFileSync(join(outDir, `${step.name}.json`), text);
        out[step.name] = json;
      } else {
        applyEdit(root, step);
      }
    }
    if (failures.length === 0) failures.push(...s.expect(out));
  } catch (err) {
    failures.push(`threw: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    rmSync(dirname(root), { recursive: true, force: true });
  }
  return { name: s.name, failures, emitted: emitted(out) };
}

export async function runAllScenarios(outRoot: string): Promise<Outcome[]> {
  aelBin(REPO_ROOT);
  rmSync(outRoot, { recursive: true, force: true });
  mkdirSync(outRoot, { recursive: true });
  const outcomes: Outcome[] = [];
  const CONCURRENCY = 6;
  for (let i = 0; i < SCENARIOS.length; i += CONCURRENCY) {
    const chunk = SCENARIOS.slice(i, i + CONCURRENCY);
    outcomes.push(...(await Promise.all(chunk.map((s) => runScenario(s, outRoot)))));
  }
  const failed = outcomes.filter((o) => o.failures.length > 0);
  if (failed.length > 0) {
    const details = failed.map((o) => `  ${o.name}: ${o.failures.join('; ')}`).join('\n');
    throw new Error(`${failed.length}/${outcomes.length} scenarios failed:\n${details}`);
  }
  return outcomes;
}

if (
  process.argv[1] &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
) {
  const { out } = parseArgs({ options: { out: { type: 'string' } } }).values;
  if (out === '') throw new Error('--out requires a directory argument');
  const explicitOut = out === undefined ? undefined : resolve(out);
  const outRoot = explicitOut ?? mkdtempSync(join(tmpdir(), 'ael-scenarios-'));
  try {
    const outcomes = await runAllScenarios(outRoot);
    for (const o of outcomes) {
      console.log(`ok   ${o.name.padEnd(22)} ${o.emitted}`);
    }
    console.log(
      `\n${outcomes.length}/${outcomes.length} scenarios produced their expected engine state`,
    );
  } finally {
    if (explicitOut === undefined) {
      rmSync(outRoot, { recursive: true, force: true });
    }
  }
}
