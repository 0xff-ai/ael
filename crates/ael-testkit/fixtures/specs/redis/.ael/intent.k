"""Redis — Intent and Active Invariants."""
import ael
import ael.impl
import ael.ref
import ext

ael.Requirement("sub_ms_hot_path") {
    title = "Sub ms hot path"
    statement = "Single-key memory-resident reads and writes complete in sub-millisecond latency."
}

ael.Requirement("configurable_durability") {
    title = "Configurable durability"
    statement = "Operators choose between ephemeral storage, point-in-time RDB snapshots, and AOF append logs."
}

ael.Requirement("async_replication") {
    title = "Async replication"
    statement = "Replicas stay eventually consistent with a primary without blocking primary writes."
}

ael.Requirement("atomic_commands") {
    title = "Atomic commands"
    statement = "Each command and MULTI/EXEC block executes atomically with respect to other clients."
}

ael.Invariant("single_threaded_keyspace") {
    category = "safety"
    title = "Single threaded keyspace"
    statement = "All keyspace mutations run on the single main event-loop thread without per-key locks."
    scope = [ref.component("keyspace"), ref.component("command_table")]
}

ael.Invariant("memory_bounded") {
    category = "budget"
    title = "Memory bounded"
    statement = "Total memory usage respects maxmemory according to maxmemory_policy when configured."
    scope = [ref.component("keyspace")]
}

ael.Invariant("no_gc_pauses") {
    category = "liveness"
    title = "No GC pauses"
    statement = "Deterministic manual memory management via zmalloc; no stop-the-world garbage collector."
    scope = [ref.component("event_loop"), ref.component("keyspace")]
}

ael.Invariant("no_expired_key_visible") {
    category = "consistency"
    title = "No expired key visible"
    statement = "A client never observes a key whose TTL has elapsed (enforced lazily on access + actively in serverCron)."
    scope = [ref.component("keyspace").state("keyspace"), ref.component("expire")]
}

ael.Invariant("deterministic_propagation") {
    category = "consistency"
    title = "Deterministic propagation"
    statement = "Mutations propagated to AOF and replicas replay to identical keyspace state (e.g. EXPIRE translated to PEXPIREAT)."
    scope = [ref.component("aof"), ref.component("replication")]
}

ael.Invariant("io_threads_no_keyspace_access") {
    category = "safety"
    title = "I/O threads no keyspace access"
    statement = "I/O threads only parse socket reads and flush reply buffers while the main thread is parked; they never access state.keyspace."
    scope = [ref.component("networking"), ref.component("keyspace").state("keyspace")]
}

ael.Invariant("watched_key_aborts_exec") {
    category = "consistency"
    title = "Watched key aborts exec"
    statement = "If any WATCHed key is modified before EXEC, EXEC aborts and returns nil without running queued commands."
    scope = [ref.component("multi"), ref.component("multi").operation("exec_cmd")]
}

ael.Invariant("aof_always_durable") {
    category = "safety"
    title = "AOF always durable"
    statement = "Committed writes are fsynced to the AOF file before replying to the client."
    scope = [ref.component("aof"), ref.component("aof").state("aof_buf")]
    holds_in = [ext.Regime {appendfsync = ["always"]}]
}

impl.Bind(ref.invariant("single_threaded_keyspace")) {
    gaps = [impl.Gap { reason = "No test is bound to this claim. The test on `io_threads_no_keyspace_access` covers I/O threads only, so a background thread that mutates the keyspace would escape." }]
}

impl.Bind(ref.invariant("no_expired_key_visible")) {
    verifiers = [impl.Symbol("expire::test_no_expired_key_visible")]
}

impl.Bind(ref.invariant("deterministic_propagation")) {
    verifiers = [
        impl.Symbol("replication::test_deterministic_propagation")
        impl.Symbol("aofrw::test_aof_rewrite_propagation")
    ]
}

impl.Bind(ref.invariant("io_threads_no_keyspace_access")) {
    verifiers = [impl.Symbol("tracking::test_io_threads_no_keyspace_access")]
}

impl.Bind(ref.invariant("watched_key_aborts_exec")) {
    verifiers = [impl.Symbol("multi::test_watched_key_aborts_exec")]
}

impl.Bind(ref.invariant("aof_always_durable")) {
    verifiers = [impl.Symbol("aof::test_aof_always_durable")]
}
