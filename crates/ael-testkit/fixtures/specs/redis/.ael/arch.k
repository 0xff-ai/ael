"""Redis — Components, Interfaces, and State."""
import ael
import ael.ref

ael.Extern("os_kernel") {
    runtime = "linux_posix"
    title = "OS kernel"
    statement = "OS kernel providing epoll/kqueue, copy-on-write fork(), and fsync()."
}

ael.Component("event_loop") {
    title = "Event loop"
    statement = "Single-threaded aeMain event loop driving file events, beforeSleep hooks, and serverCron."
    runtime = "main_event_loop"
    uses = [
        ref.Component("networking")
        ref.Component("command_table")
        ref.Component("expire")
        ref.Component("persistence")
        ref.Component("replication")
        ref.Extern("os_kernel")
    ]
}

ael.Component("networking") {
    title = "Networking"
    statement = "Client socket I/O, RESP2/RESP3 parsing, and reply buffering (optionally offloaded to I/O threads)."
    runtime = "main_event_loop + io_threads"
    uses = [ref.Component("command_table")]
    forbids = [ref.Component("keyspace")]
    implements = [ref.Interface("resp3")]
    preserves = [ref.Invariant("io_threads_no_keyspace_access")]
}

ael.Component("command_table") {
    title = "Command table"
    statement = "Command lookup, ACL/arity validation, dispatch, and replication/AOF propagation."
    runtime = "main_event_loop"
    uses = [
        ref.Component("keyspace")
        ref.Component("expire")
        ref.Component("multi")
        ref.Component("aof")
        ref.Component("replication")
    ]
    satisfies = [ref.Requirement("sub_ms_hot_path"), ref.Requirement("atomic_commands")]
    preserves = [ref.Invariant("deterministic_propagation"), ref.Invariant("single_threaded_keyspace")]
}

ael.Component("keyspace") {
    title = "Keyspace"
    statement = "Per-DB hash tables and adaptive data-type encodings (listpack, hashtable, skiplist)."
    runtime = "main_event_loop"
    forbids = [ref.Component("networking")]
    implements = [ref.Interface("module_api")]
    preserves = [ref.Invariant("memory_bounded"), ref.Invariant("no_expired_key_visible"), ref.Invariant("no_gc_pauses"), ref.Invariant("single_threaded_keyspace")]
}

ael.Component("expire") {
    title = "Expire"
    statement = "Lazy read-time TTL checks and probabilistic active expiration in serverCron."
    runtime = "main_event_loop"
    uses = [ref.Component("keyspace"), ref.Component("aof"), ref.Component("replication")]
    preserves = [ref.Invariant("no_expired_key_visible"), ref.Invariant("deterministic_propagation")]
}

ael.Component("multi") {
    title = "Multi"
    statement = "MULTI/EXEC command queueing and optimistic WATCH key invalidation."
    runtime = "main_event_loop"
    uses = [ref.Component("keyspace"), ref.Component("command_table")]
    satisfies = [ref.Requirement("atomic_commands")]
    preserves = [ref.Invariant("watched_key_aborts_exec")]
}

ael.Component("persistence") {
    title = "Persistence"
    statement = "Durable snapshot (RDB) and append-only log (AOF) subsystem."
    satisfies = [ref.Requirement("configurable_durability")]
}

ael.Component("rdb") {
    parent = ref.Component("persistence")
    title = "RDB"
    statement = "Point-in-time binary snapshot writer and loader using forked COW children."
    runtime = "main_event_loop + forked_child"
    uses = [ref.Component("keyspace"), ref.Extern("os_kernel")]
    forbids = [ref.Component("networking")]
    implements = [ref.Interface("rdb_format")]
}

ael.Component("aof") {
    parent = ref.Component("persistence")
    title = "AOF"
    statement = "Append-only command log, beforeSleep flush, bio async fsync, and forked rewrite."
    runtime = "main_event_loop + bio_fsync_thread + forked_child"
    uses = [ref.Component("keyspace"), ref.Extern("os_kernel")]
    forbids = [ref.Component("networking")]
    preserves = [ref.Invariant("aof_always_durable"), ref.Invariant("deterministic_propagation")]
}

ael.Component("replication") {
    title = "Replication"
    statement = "Asynchronous primary-to-replica streaming, PSYNC2 partial resync, and replication backlog."
    runtime = "main_event_loop"
    uses = [ref.Component("keyspace"), ref.Component("rdb"), ref.Component("networking")]
    implements = [ref.Interface("psync2")]
    satisfies = [ref.Requirement("async_replication")]
    preserves = [ref.Invariant("deterministic_propagation")]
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
    preserves = [ref.Invariant("deterministic_propagation")]
}

ael.Interface("module_api") {
    mechanism = "plugin"
    title = "Module API"
    statement = "Stable C ABI (RedisModule_*) for third-party data types and commands."
    compatibility = "Additive C ABI stability across minor releases."
}

ael.State(ref.Component("keyspace"), "keyspace") {
    access = "shared_write"
    title = "Keyspace"
    statement = "Per-DB key dict + expires dict storing robj values with adaptive internal encodings."
    guarantees = {
        durability = "Lost when the process exits. A restart restores what the last RDB snapshot and the flushed AOF hold, and nothing if both are off."
        isolation = "A command sees the complete result of every earlier command and no part of another. A forked child sees the keyspace as it was at the fork."
    }
    preserves = [ref.Invariant("no_expired_key_visible")]
}

ael.State(ref.Component("networking"), "client_conn") {
    access = "shared_write"
    title = "Client conn"
    statement = "Per-client query buffer, reply buffer, ACL user, MULTI queue, and WATCHed keys."
    guarantees = {
        durability = "None. Lost when the client disconnects or the process exits, along with queued commands and WATCHed keys."
        isolation = "The main thread and the I/O threads never see each other's partly written buffers."
    }
    phases = [
        ael.Phase("Connected")
        ael.Phase("InMulti") {statement = "Commands are queued until EXEC."}
        ael.Phase("Blocked")
        ael.Phase("PubSub")
        ael.Phase("Closing")
    ]
    transitions = [
        ael.Transition { from = ref.Phase("Connected"), to = ref.Phase("InMulti"), via = [ref.Component("command_table").operation("key_write_cmd")], condition = "MULTI" }
        ael.Transition { from = ref.Phase("InMulti"), to = ref.Phase("Connected"), via = [ref.Component("multi").operation("exec_cmd")], condition = "EXEC | DISCARD" }
    ]
}

ael.State(ref.Component("aof"), "aof_buf") {
    access = "shared_write"
    title = "AOF buf"
    statement = "In-memory command buffer flushed to disk in beforeSleep and fsynced per appendfsync policy."
    guarantees = {
        durability = "Commands not yet flushed are lost when the process exits. Flushed commands survive a process crash, and survive power loss once fsynced."
        isolation = "A flush contains only the complete effects of commands that have run."
    }
    preserves = [ref.Invariant("aof_always_durable")]
}

ael.State(ref.Component("replication"), "repl_backlog") {
    access = "shared_write"
    derived_from = ref.Component("keyspace").state("keyspace")
    title = "Repl backlog"
    statement = "Fixed-size circular buffer of recent replication stream bytes for partial resync."
    guarantees = {
        durability = "None. Lost when the process exits."
        isolation = "A resuming replica reads an unbroken range of stream bytes, or falls back to a full sync if part of the range was overwritten."
        freshness = "Includes the latest write the primary has propagated."
    }
}

ael.State(ref.Component("rdb"), "rdb_child") {
    access = "shared_write"
    title = "RDB child"
    statement = "Lifecycle state of background COW snapshot child process."
    guarantees = {
        durability = "None. Lost when the process exits. The previous RDB file stays in place if the snapshot had not finished."
        isolation = "Every command sees the current phase, so none starts a snapshot while another is running."
    }
    phases = [
        ael.Phase("Idle")
        ael.Phase("Forked")
        ael.Phase("Writing")
        ael.Phase("Renaming") {statement = "The temporary RDB file is fsynced, and the atomic rename has not finished."}
    ]
    transitions = [
        ael.Transition { from = ref.Phase("Idle"), to = ref.Phase("Forked"), via = [ref.Component("rdb").operation("bgsave_cmd"), ref.Component("replication").operation("psync_cmd")], condition = "no active child" }
        ael.Transition { from = ref.Phase("Forked"), to = ref.Phase("Writing"), via = [ref.Component("rdb").operation("bgsave_cmd")] }
        ael.Transition { from = ref.Phase("Writing"), to = ref.Phase("Renaming"), via = [ref.Component("rdb").operation("bgsave_cmd")], condition = "temp RDB fsynced" }
        ael.Transition { from = ref.Phase("Renaming"), to = ref.Phase("Idle"), via = [ref.Component("rdb").operation("bgsave_cmd")], condition = "atomic rename + SIGCHLD reaped" }
    ]
}
