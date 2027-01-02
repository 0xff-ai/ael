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
    title = "Single threaded keyspace"
    statement = "All keyspace mutations run on the single main event-loop thread without per-key locks."
    scope = [ref.Component("keyspace"), ref.Component("command_table")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap { reason = "No test is bound to this claim. The test on `io_threads_no_keyspace_access` covers I/O threads only, so a background thread that mutates the keyspace would escape." }]
        }
    ]
}

ael.Invariant("memory_bounded") {
    title = "Memory bounded"
    statement = "Total memory usage respects maxmemory according to maxmemory_policy when configured."
    scope = [ref.Component("keyspace")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap { reason = "No eviction benchmark or test is bound to this claim, so a path that allocates past maxmemory would escape." }]
        }
    ]
}

ael.Invariant("no_gc_pauses") {
    title = "No GC pauses"
    statement = "Deterministic manual memory management via zmalloc; no stop-the-world garbage collector."
    scope = [ref.Component("event_loop"), ref.Component("keyspace")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap { reason = "No latency tail test is bound to this claim, so an unbounded stop-the-world pause would escape." }]
        }
    ]
}

ael.Invariant("no_expired_key_visible") {
    title = "No expired key visible"
    statement = "A client never observes a key whose TTL has elapsed (enforced lazily on access + actively in serverCron)."
    scope = [ref.State("keyspace"), ref.Component("expire")]
    binds = [impl.Bind {verifiers = [impl.Symbol("expire::test_no_expired_key_visible")]}]
}

ael.Invariant("deterministic_propagation") {
    title = "Deterministic propagation"
    statement = "Mutations propagated to AOF and replicas replay to identical keyspace state (e.g. EXPIRE translated to PEXPIREAT)."
    scope = [ref.Component("aof"), ref.Component("replication")]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("replication::test_deterministic_propagation")
                impl.Symbol("aofrw::test_aof_rewrite_propagation")
            ]
        }
    ]
}

ael.Invariant("io_threads_no_keyspace_access") {
    title = "I/O threads no keyspace access"
    statement = "I/O threads only parse socket reads and flush reply buffers while the main thread is parked; they never access state.keyspace."
    scope = [ref.Component("networking"), ref.State("keyspace")]
    binds = [impl.Bind {verifiers = [impl.Symbol("tracking::test_io_threads_no_keyspace_access")]}]
}

ael.Invariant("watched_key_aborts_exec") {
    title = "Watched key aborts exec"
    statement = "If any WATCHed key is modified before EXEC, EXEC aborts and returns nil without running queued commands."
    scope = [ref.Component("multi"), ref.Operation("exec_cmd")]
    binds = [impl.Bind {verifiers = [impl.Symbol("multi::test_watched_key_aborts_exec")]}]
}

ael.Invariant("aof_always_durable") {
    title = "AOF always durable"
    statement = "Committed writes are fsynced to the AOF file before replying to the client."
    scope = [ref.Component("aof"), ref.State("aof_buf")]
    holds_in = [ext.Regime {appendfsync = ["always"]}]
    binds = [impl.Bind {verifiers = [impl.Symbol("aof::test_aof_always_durable")]}]
}
