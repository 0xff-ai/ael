"""Redis — Operations, Flows, and Active Reasoning."""
import ael
import ael.impl
import ael.ref
import ext

ext.RedisCommand(ref.Component("command_table"), "key_write_cmd") {
    exposed_on = ref.Interface("resp3")
    arity = -2
    flags = ["write"]
    acl = ["@write"]
    title = "Key-writing commands"
    statement = "Standard mutating key commands (SET, HSET, LPUSH, ZADD, DEL, etc.)."
    reads = [ref.Component("keyspace").state("keyspace"), ref.Component("networking").state("client_conn")]
    writes = [ref.Component("keyspace").state("keyspace"), ref.Component("aof").state("aof_buf"), ref.Component("replication").state("repl_backlog")]
    effects = ["allocates"]
    pre = ["client authenticated & ACL permits command", "memory within maxmemory or eviction succeeds"]
    post = ["dirty counter incremented", "WATCHed clients flagged CLIENT_DIRTY_CAS", "deterministic mutation propagated to AOF & replicas"]
    errors = {
        OOM = "reject write when maxmemory exceeded and policy is noeviction"
        READONLY = "reject write on read-only replica"
        WRONGTYPE = "reject when target key holds an incompatible data type"
    }
    satisfies = [ref.Requirement("sub_ms_hot_path"), ref.Requirement("atomic_commands")]
    preserves = [ref.Invariant("no_expired_key_visible"), ref.Invariant("deterministic_propagation")]
}

ext.RedisCommand(ref.Component("multi"), "exec_cmd") {
    exposed_on = ref.Interface("resp3")
    arity = 1
    flags = ["noscript", "loading", "stale"]
    acl = ["@fast", "@transaction"]
    title = "EXEC"
    statement = "Atomically execute all commands queued in client_conn MULTI state unless WATCHed keys changed."
    reads = [ref.Component("networking").state("client_conn"), ref.Component("keyspace").state("keyspace")]
    writes = [ref.Component("networking").state("client_conn"), ref.Component("keyspace").state("keyspace"), ref.Component("aof").state("aof_buf"), ref.Component("replication").state("repl_backlog")]
    pre = ["client_conn is in InMulti state"]
    post = ["either all queued commands execute back-to-back without interleaving, or none execute if dirty CAS"]
    errors = {
        EXECABORT = "discard transaction if a syntax/arity error occurred during queueing"
        NilReply = "abort without executing if any WATCHed key was modified (CLIENT_DIRTY_CAS)"
    }
    satisfies = [ref.Requirement("atomic_commands")]
    preserves = [ref.Invariant("watched_key_aborts_exec"), ref.Invariant("deterministic_propagation")]
}

ext.RedisCommand(ref.Component("rdb"), "bgsave_cmd") {
    exposed_on = ref.Interface("resp3")
    arity = -1
    flags = ["admin", "noscript", "no_prop_ok"]
    acl = ["@admin", "@slow", "@dangerous"]
    title = "BGSAVE"
    statement = "Fork a COW child process to write a point-in-time RDB snapshot."
    reads = [ref.Component("keyspace").state("keyspace"), ref.Component("rdb").state("rdb_child")]
    writes = [ref.Component("rdb").state("rdb_child")]
    effects = ["io"]
    pre = ["no RDB or AOF child process currently running"]
    post = ["child process serializes frozen keyspace snapshot to temp RDB and atomically renames on exit"]
    errors = {
        ChildRunning = "reject when another background save/rewrite is already active"
        ForkFailed = "return OS fork error; parent state unchanged"
    }
    satisfies = [ref.Requirement("configurable_durability")]
}

ext.RedisCommand(ref.Component("replication"), "psync_cmd") {
    exposed_on = ref.Interface("psync2")
    arity = 3
    flags = ["readonly", "admin", "noscript"]
    acl = ["@admin", "@slow", "@dangerous"]
    title = "PSYNC"
    statement = "Negotiate partial resync from repl_backlog or trigger full RDB transfer to a replica."
    reads = [ref.Component("replication").state("repl_backlog"), ref.Component("keyspace").state("keyspace")]
    writes = [ref.Component("rdb").state("rdb_child")]
    satisfies = [ref.Requirement("async_replication")]
    preserves = [ref.Invariant("deterministic_propagation")]
}

ael.Flow("command_lifecycle") {
    mode = "pipeline"
    title = "Command lifecycle"
    statement = "End-to-end main-thread lifecycle of a mutating Redis command from RESP parse to AOF/replica propagation."
    trigger = ref.Component("command_table").operation("key_write_cmd")
    effects = { forbids = ["blocking"] }
    steps = [
        "1. networking reads socket & parses RESP frame (main thread or I/O thread)"
        "2. command_table validates ACL, arity, and maxmemory eviction policy"
        ref.Component("command_table").operation("key_write_cmd")
        "4. keyspace marks dirty & notifies WATCHing clients"
        "5. command_table appends deterministic commands to state.aof_buf & state.repl_backlog"
        "6. beforeSleep flushes state.aof_buf and client reply buffers"
    ]
    preserves = [ref.Invariant("no_expired_key_visible"), ref.Invariant("deterministic_propagation"), ref.Invariant("io_threads_no_keyspace_access")]
}

ael.Flow("before_sleep") {
    mode = "loop"
    title = "Before sleep"
    statement = "Event-loop pre-poll hook flushing AOF buffers, unblocking clients, and fanning out I/O replies."
    trigger = "hook: aeMain beforeSleep (every event-loop iteration)"
    steps = [
        "1. unblock clients ready from blocking operations"
        "2. flush state.aof_buf to disk (and fsync if appendfsync == always)"
        "3. fan out pending reads/writes to I/O threads if io_threads > 1"
        "4. flush pending reply buffers to client sockets"
    ]
    preserves = [ref.Invariant("aof_always_durable"), ref.Invariant("io_threads_no_keyspace_access")]
}

ael.Flow("server_cron") {
    mode = "loop"
    title = "Server cron"
    statement = "Periodic 10Hz background maintenance loop for active key expiry, child reaping, and replication heartbeats."
    trigger = "timer: serverCron (10Hz default)"
    steps = [
        "1. sample and delete expired keys in state.keyspace (active expiry)"
        "2. reap finished RDB/AOF child processes (waitpid) and update state.rdb_child"
        "3. send replication heartbeats and prune timed-out replicas"
    ]
    preserves = [ref.Invariant("no_expired_key_visible")]
}

ael.Decision("fork_cow_snapshots") {
    title = "Fork COW snapshots"
    statement = "Use OS fork() + copy-on-write for BGSAVE and AOF rewrite."
    rationale = "Preserves invariant.single_threaded_keyspace with zero hot-path locking or MVCC overhead."
    rejected_alternatives = {
        mvcc_keyspace = "Adds memory and pointer indirection overhead to every single-key hot-path operation."
        stop_the_world_dump = "Freezes command processing for seconds on multi-GB datasets, violating requirement.sub_ms_hot_path."
    }
    affects = [ref.Component("rdb"), ref.Component("aof"), ref.Component("rdb").operation("bgsave_cmd")]
    assumes = [ref.Assumption("os_cow_fork"), ref.Assumption("cow_memory_headroom")]
}

ael.Assumption("os_cow_fork") {
    title = "OS COW fork"
    statement = "The OS implements fork() with copy-on-write page tables without eagerly duplicating heap pages."
    if_broken = "BGSAVE stalls the main event loop and immediately doubles RSS."
}

ael.Assumption("cow_memory_headroom") {
    title = "COW memory headroom"
    statement = "Host RAM has sufficient headroom for pages dirtied while a forked RDB/AOF child runs."
    if_broken = "Write-heavy workloads during BGSAVE trigger the OS OOM killer."
}

ael.Assumption("everysec_fsync_within_2s") {
    title = "Two-second fsync window"
    statement = "Under appendfsync=everysec, the bio fsync thread completes disk sync within 2 seconds."
    if_broken = "beforeSleep delays writes on the main event loop until fsync finishes."
}

# --- Implementation Bindings ---

impl.Bind(ref.Component("command_table").operation("key_write_cmd")) {
    code = [
        impl.Symbol("server::call")
        impl.Symbol("server::processCommand")
    ]
}

impl.Bind(ref.Component("multi").operation("exec_cmd")) {
    code = [impl.Symbol("multi::execCommand")]
}

impl.Bind(ref.Component("rdb").operation("bgsave_cmd")) {
    code = [
        impl.Symbol("rdb::bgsaveCommand")
        impl.Symbol("rdb::rdbSaveBackground")
    ]
}

impl.Bind(ref.Component("replication").operation("psync_cmd")) {
    code = [
        impl.Symbol("replication::syncCommand")
        impl.Symbol("replication::masterTryPartialResynchronization")
    ]
}
