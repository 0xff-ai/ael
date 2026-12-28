"""Redis — Components, Interfaces, and State."""
import ael
import ael.ref

ael.Component("os_kernel") {
    external = True
    runtime = "linux_posix"
    title = "OS kernel"
    statement = "OS kernel providing epoll/kqueue, copy-on-write fork(), and fsync()."
}

ael.Component("event_loop") {
    title = "Event loop"
    statement = "Single-threaded aeMain event loop driving file events, beforeSleep hooks, and serverCron."
    runtime = "main_event_loop"
    uses = [
        ref.component("networking")
        ref.component("command_table")
        ref.component("expire")
        ref.component("persistence")
        ref.component("replication")
        ref.component("os_kernel")
    ]
}

ael.Component("networking") {
    title = "Networking"
    statement = "Client socket I/O, RESP2/RESP3 parsing, and reply buffering (optionally offloaded to I/O threads)."
    runtime = "main_event_loop + io_threads"
    uses = [ref.component("command_table")]
    forbids = [ref.component("keyspace")]
    implements = [ref.interface("resp3")]
    preserves = [ref.invariant("io_threads_no_keyspace_access")]
}

ael.Component("command_table") {
    title = "Command table"
    statement = "Command lookup, ACL/arity validation, dispatch, and replication/AOF propagation."
    runtime = "main_event_loop"
    uses = [
        ref.component("keyspace")
        ref.component("expire")
        ref.component("multi")
        ref.component("aof")
        ref.component("replication")
    ]
    satisfies = [ref.requirement("sub_ms_hot_path"), ref.requirement("atomic_commands")]
    preserves = [ref.invariant("deterministic_propagation"), ref.invariant("single_threaded_keyspace")]
}

ael.Component("keyspace") {
    title = "Keyspace"
    statement = "Per-DB hash tables and adaptive data-type encodings (listpack, hashtable, skiplist)."
    runtime = "main_event_loop"
    forbids = [ref.component("networking")]
    implements = [ref.interface("module_api")]
    preserves = [ref.invariant("memory_bounded"), ref.invariant("no_expired_key_visible"), ref.invariant("no_gc_pauses"), ref.invariant("single_threaded_keyspace")]
}

ael.Component("expire") {
    title = "Expire"
    statement = "Lazy read-time TTL checks and probabilistic active expiration in serverCron."
    runtime = "main_event_loop"
    uses = [ref.component("keyspace"), ref.component("aof"), ref.component("replication")]
    preserves = [ref.invariant("no_expired_key_visible"), ref.invariant("deterministic_propagation")]
}

ael.Component("multi") {
    title = "Multi"
    statement = "MULTI/EXEC command queueing and optimistic WATCH key invalidation."
    runtime = "main_event_loop"
    uses = [ref.component("keyspace"), ref.component("command_table")]
    satisfies = [ref.requirement("atomic_commands")]
    preserves = [ref.invariant("watched_key_aborts_exec")]
}

ael.Component("persistence") {
    title = "Persistence"
    statement = "Durable snapshot (RDB) and append-only log (AOF) subsystem."
    satisfies = [ref.requirement("configurable_durability")]
}

ael.Component("rdb") {
    parent = ref.component("persistence")
    title = "RDB"
    statement = "Point-in-time binary snapshot writer and loader using forked COW children."
    runtime = "main_event_loop + forked_child"
    uses = [ref.component("keyspace"), ref.component("os_kernel")]
    forbids = [ref.component("networking")]
    implements = [ref.interface("rdb_format")]
}

ael.Component("aof") {
    parent = ref.component("persistence")
    title = "AOF"
    statement = "Append-only command log, beforeSleep flush, bio async fsync, and forked rewrite."
    runtime = "main_event_loop + bio_fsync_thread + forked_child"
    uses = [ref.component("keyspace"), ref.component("os_kernel")]
    forbids = [ref.component("networking")]
    preserves = [ref.invariant("aof_always_durable"), ref.invariant("deterministic_propagation")]
}

ael.Component("replication") {
    title = "Replication"
    statement = "Asynchronous primary-to-replica streaming, PSYNC2 partial resync, and replication backlog."
    runtime = "main_event_loop"
    uses = [ref.component("keyspace"), ref.component("rdb"), ref.component("networking")]
    implements = [ref.interface("psync2")]
    satisfies = [ref.requirement("async_replication")]
    preserves = [ref.invariant("deterministic_propagation")]
}

ael.Interface("resp3") {
    mechanism = "wire"
    title = "RESP3"
    statement = "Client-server RESP2/RESP3 wire protocol supporting pipelining, inline commands, and push frames."
    compatibility = "Backward-compatible with RESP2 clients by default; HELLO 3 upgrades session."
}

ael.Interface("rdb_format") {
    mechanism = "format"
    title = "RDB format"
    statement = "Versioned compact binary snapshot format for full keyspace persistence and full-resync transfer."
    compatibility = "Forward-compatible loader supports historical RDB versions."
}

ael.Interface("psync2") {
    mechanism = "stream"
    title = "Psync2"
    statement = "Primary-replica replication stream using dual replids, monotonic byte offsets, and REPLCONF ACK."
    delivery = "ordered-byte-stream with partial resync from repl_backlog or fallback to full RDB sync"
    preserves = [ref.invariant("deterministic_propagation")]
}

ael.Interface("module_api") {
    mechanism = "plugin"
    title = "Module API"
    statement = "Stable C ABI (RedisModule_*) for third-party data types and commands."
    compatibility = "Additive C ABI stability across minor releases."
}

ael.State(ref.component("keyspace"), "keyspace") {
    access = "shared_write"
    form = "store"
    persistence = "memory"
    title = "Keyspace"
    statement = "Per-DB key dict + expires dict storing robj values with adaptive internal encodings."
    preserves = [ref.invariant("no_expired_key_visible")]
}

ael.State(ref.component("networking"), "client_conn") {
    access = "shared_write"
    form = "model"
    persistence = "memory"
    title = "Client conn"
    statement = "Per-client query buffer, reply buffer, ACL user, MULTI queue, and WATCHed keys."
    phases = ["Connected", "InMulti", "Blocked", "PubSub", "Closing"]
    transitions = [
        ael.Transition { from = "Connected", to = "InMulti", via = [ref.component("command_table").operation("key_write_cmd")], condition = "MULTI" }
        ael.Transition { from = "InMulti", to = "Connected", via = [ref.component("multi").operation("exec_cmd")], condition = "EXEC | DISCARD" }
    ]
}

ael.State(ref.component("aof"), "aof_buf") {
    access = "shared_write"
    form = "log"
    persistence = "disk"
    title = "AOF buf"
    statement = "In-memory command buffer flushed to disk in beforeSleep and fsynced per appendfsync policy."
    preserves = [ref.invariant("aof_always_durable")]
}

ael.State(ref.component("replication"), "repl_backlog") {
    access = "shared_write"
    form = "log"
    persistence = "memory"
    derived_from = ref.component("keyspace").state("keyspace")
    consistency = "eventual"
    title = "Repl backlog"
    statement = "Fixed-size circular buffer of recent replication stream bytes for partial resync."
}

ael.State(ref.component("rdb"), "rdb_child") {
    access = "shared_write"
    form = "model"
    persistence = "memory"
    title = "RDB child"
    statement = "Lifecycle state of background COW snapshot child process."
    phases = ["Idle", "Forked", "Writing", "Renaming"]
    transitions = [
        ael.Transition { from = "Idle", to = "Forked", via = [ref.component("rdb").operation("bgsave_cmd"), ref.component("replication").operation("psync_cmd")], condition = "no active child" }
        ael.Transition { from = "Forked", to = "Writing", via = [ref.component("rdb").operation("bgsave_cmd")] }
        ael.Transition { from = "Writing", to = "Renaming", via = [ref.component("rdb").operation("bgsave_cmd")], condition = "temp RDB fsynced" }
        ael.Transition { from = "Renaming", to = "Idle", via = [ref.component("rdb").operation("bgsave_cmd")], condition = "atomic rename + SIGCHLD reaped" }
    ]
}
