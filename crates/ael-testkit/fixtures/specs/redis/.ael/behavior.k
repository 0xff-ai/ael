"""Redis — Operations, Flows, Config, and Active Reasoning."""
import ael
import ael.impl
import ael.ref
import ext

ext.RedisCommand(ref.component("command_table"), "key_write_cmd") {
    interface = ref.interface("resp3")
    arity = -2
    flags = ["write"]
    acl = ["@write"]
    title = "Key-writing commands"
    statement = "Standard mutating key commands (SET, HSET, LPUSH, ZADD, DEL, etc.)."
    reads = [ref.component("keyspace").state("keyspace"), ref.component("networking").state("client_conn")]
    writes = [ref.component("keyspace").state("keyspace"), ref.component("aof").state("aof_buf"), ref.component("replication").state("repl_backlog")]
    effects = ["allocates"]
    pre = ["client authenticated & ACL permits command", "memory within maxmemory or eviction succeeds"]
    post = ["dirty counter incremented", "WATCHed clients flagged CLIENT_DIRTY_CAS", "deterministic mutation propagated to AOF & replicas"]
    errors = {
        OOM = "reject write when maxmemory exceeded and policy is noeviction"
        READONLY = "reject write on read-only replica"
        WRONGTYPE = "reject when target key holds an incompatible data type"
    }
    when = [ael.ConfigGate { config = ref.component("keyspace").config("maxmemory_policy"), any_of = ["noeviction", "allkeys-lru", "volatile-lru", "allkeys-lfu", "volatile-ttl"] }]
    satisfies = [ref.requirement("sub_ms_hot_path"), ref.requirement("atomic_commands")]
    preserves = [ref.invariant("no_expired_key_visible"), ref.invariant("deterministic_propagation")]
}

ext.RedisCommand(ref.component("multi"), "exec_cmd") {
    interface = ref.interface("resp3")
    arity = 1
    flags = ["noscript", "loading", "stale"]
    acl = ["@fast", "@transaction"]
    title = "EXEC"
    statement = "Atomically execute all commands queued in client_conn MULTI state unless WATCHed keys changed."
    reads = [ref.component("networking").state("client_conn"), ref.component("keyspace").state("keyspace")]
    writes = [ref.component("networking").state("client_conn"), ref.component("keyspace").state("keyspace"), ref.component("aof").state("aof_buf"), ref.component("replication").state("repl_backlog")]
    pre = ["client_conn is in InMulti state"]
    post = ["either all queued commands execute back-to-back without interleaving, or none execute if dirty CAS"]
    errors = {
        EXECABORT = "discard transaction if a syntax/arity error occurred during queueing"
        NilReply = "abort without executing if any WATCHed key was modified (CLIENT_DIRTY_CAS)"
    }
    satisfies = [ref.requirement("atomic_commands")]
    preserves = [ref.invariant("watched_key_aborts_exec"), ref.invariant("deterministic_propagation")]
}

ext.RedisCommand(ref.component("rdb"), "bgsave_cmd") {
    interface = ref.interface("resp3")
    arity = -1
    flags = ["admin", "noscript", "no_prop_ok"]
    acl = ["@admin", "@slow", "@dangerous"]
    title = "BGSAVE"
    statement = "Fork a COW child process to write a point-in-time RDB snapshot."
    reads = [ref.component("keyspace").state("keyspace"), ref.component("rdb").state("rdb_child")]
    writes = [ref.component("rdb").state("rdb_child")]
    effects = ["io"]
    pre = ["no RDB or AOF child process currently running"]
    post = ["child process serializes frozen keyspace snapshot to temp RDB and atomically renames on exit"]
    errors = {
        ChildRunning = "reject when another background save/rewrite is already active"
        ForkFailed = "return OS fork error; parent state unchanged"
    }
    satisfies = [ref.requirement("configurable_durability")]
}

ext.RedisCommand(ref.component("replication"), "psync_cmd") {
    interface = ref.interface("psync2")
    arity = 3
    flags = ["readonly", "admin", "noscript"]
    acl = ["@admin", "@slow", "@dangerous"]
    title = "PSYNC"
    statement = "Negotiate partial resync from repl_backlog or trigger full RDB transfer to a replica."
    reads = [ref.component("replication").state("repl_backlog"), ref.component("keyspace").state("keyspace")]
    writes = [ref.component("rdb").state("rdb_child")]
    satisfies = [ref.requirement("async_replication")]
    preserves = [ref.invariant("deterministic_propagation")]
}

ael.Flow("command_lifecycle") {
    mode = "pipeline"
    title = "Command lifecycle"
    statement = "End-to-end main-thread lifecycle of a mutating Redis command from RESP parse to AOF/replica propagation."
    trigger = ref.component("command_table").operation("key_write_cmd")
    effects = { forbids = ["blocking"] }
    steps = [
        "1. networking reads socket & parses RESP frame (main thread or I/O thread)"
        "2. command_table validates ACL, arity, and maxmemory eviction policy"
        ref.component("command_table").operation("key_write_cmd")
        "4. keyspace marks dirty & notifies WATCHing clients"
        "5. command_table appends deterministic commands to state.aof_buf & state.repl_backlog"
        "6. beforeSleep flushes state.aof_buf and client reply buffers"
    ]
    preserves = [ref.invariant("no_expired_key_visible"), ref.invariant("deterministic_propagation"), ref.invariant("io_threads_no_keyspace_access")]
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
    preserves = [ref.invariant("aof_always_durable"), ref.invariant("io_threads_no_keyspace_access")]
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
    preserves = [ref.invariant("no_expired_key_visible")]
}

ext.RedisConfig(ref.component("aof"), "appendfsync") {
    values = ["always", "everysec", "no"]
    default = "everysec"
    runtime_mutable = True
    title = "appendfsync"
    statement = "Controls when AOF writes are fsynced to disk."
}

ext.RedisConfig(ref.component("keyspace"), "maxmemory_policy") {
    values = ["noeviction", "allkeys-lru", "volatile-lru", "allkeys-lfu", "volatile-ttl"]
    default = "noeviction"
    runtime_mutable = True
    title = "maxmemory-policy"
    statement = "Eviction behavior when memory usage reaches maxmemory."
}

ext.RedisConfig(ref.component("networking"), "io_threads") {
    values = ["1", "2", "4", "8"]
    default = "1"
    runtime_mutable = False
    title = "io-threads"
    statement = "Number of threads used for parallel socket read/write I/O (command execution stays single-threaded)."
}

ael.Decision("fork_cow_snapshots") {
    title = "Fork COW snapshots"
    statement = "Use OS fork() + copy-on-write for BGSAVE and AOF rewrite."
    rationale = "Preserves constraint.single_threaded_keyspace with zero hot-path locking or MVCC overhead."
    rejected_alternatives = {
        mvcc_keyspace = "Adds memory and pointer indirection overhead to every single-key hot-path operation."
        stop_the_world_dump = "Freezes command processing for seconds on multi-GB datasets, violating requirement.sub_ms_hot_path."
    }
    governs = [ref.component("rdb"), ref.component("aof"), ref.component("rdb").operation("bgsave_cmd")]
    assumes = [ref.assumption("os_cow_fork"), ref.assumption("cow_memory_headroom")]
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

impl.Bind(ref.component("command_table").operation("key_write_cmd")) {
    code = [
        impl.symbol("server::call")
        impl.symbol("server::processCommand")
    ]
}

impl.Bind(ref.component("multi").operation("exec_cmd")) {
    code = [impl.symbol("multi::execCommand")]
}

impl.Bind(ref.component("rdb").operation("bgsave_cmd")) {
    code = [
        impl.symbol("rdb::bgsaveCommand")
        impl.symbol("rdb::rdbSaveBackground")
    ]
}

impl.Bind(ref.component("replication").operation("psync_cmd")) {
    code = [
        impl.symbol("replication::syncCommand")
        impl.symbol("replication::masterTryPartialResynchronization")
    ]
}
