"""SQLite — Intent, Architecture, Behavior, and Active Reasoning."""
import ael
import ael.impl
import ael.ref
import ext

# --- Intent & Guarantees ---

ael.Requirement("acid_transactions") {
    title = "Acid transactions"
    statement = "Transactions are Atomic, Consistent, Isolated, and Durable even across process crashes and power loss."
}

ael.Requirement("zero_config_embedded") {
    title = "Zero config embedded"
    statement = "Applications link SQLite directly as a self-contained in-process library operating on a single database file."
}

ael.Requirement("concurrent_readers_in_wal") {
    title = "Concurrent readers in WAL"
    statement = "Readers do not block writers and writers do not block readers when WAL mode is enabled."
}

ael.Invariant("no_daemon_process") {
    category = "safety"
    title = "No daemon process"
    statement = "No background server process; multi-process coordination uses OS file locking and shared memory via VFS."
    scope = [ref.Component("pager"), ref.Component("wal"), ref.Extern("os_vfs")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap { reason = "No test is bound to this claim. A coordinator process started when a database opens would escape." }]
        }
    ]
}

ael.Invariant("backward_compat_file_format") {
    category = "safety"
    title = "Backward compat file format"
    statement = "SQLite3 database files remain readable and writable across releases without migration (stable through 2050)."
    scope = [ref.Interface("db_file_v3")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap { reason = "No test is bound that opens files written by another release. A page layout change that older releases cannot read would escape." }]
        }
    ]
}

ael.Invariant("atomic_commit_on_power_loss") {
    category = "safety"
    title = "Atomic commit on power loss"
    statement = "After power loss or process crash, the database recovers either all pages of a committed transaction or none."
    scope = [ref.Component("pager"), ref.Component("wal"), ref.State("db_file"), ref.State("wal_file")]
    holds_in = [
        ext.Regime {journal_mode = ["WAL"], synchronous = ["NORMAL", "FULL", "EXTRA"]}
        ext.Regime {journal_mode = ["DELETE", "TRUNCATE", "PERSIST"], synchronous = ["FULL", "EXTRA"]}
    ]
    assumes = [ref.Assumption("fsync_is_durable")]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("crash::test_crash_recovery")
                impl.Symbol("crash8::test_crash_8k_pages")
                impl.Symbol("crash::test_power_loss_atomic_commit")
            ]
        }
    ]
}

ael.Invariant("wal_commit_durable") {
    category = "safety"
    title = "WAL commit durable"
    statement = "A transaction whose commit returned to the caller survives power loss."
    scope = [ref.Component("wal"), ref.State("wal_file")]
    holds_in = [ext.Regime {journal_mode = ["WAL"], synchronous = ["FULL", "EXTRA"]}]
    assumes = [ref.Assumption("fsync_is_durable")]
    binds = [impl.Bind {verifiers = [impl.Symbol("walcrash::test_wal_commit_survives_power_loss")]}]
}

ael.Invariant("single_writer_serialization") {
    category = "consistency"
    title = "Single writer serialization"
    statement = "At most one connection across all OS processes mutates the database file or WAL at any moment."
    scope = [ref.State("file_lock"), ref.Component("pager"), ref.Component("wal")]
    assumes = [ref.Assumption("posix_locks_honored")]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("lock::test_single_writer_lock")
                impl.Symbol("wal::test_wal_writer_serialization")
            ]
        }
    ]
}

ael.Invariant("wal_snapshot_isolation") {
    category = "consistency"
    title = "WAL snapshot isolation"
    statement = "A WAL reader sees a consistent point-in-time snapshot pinned at its read-mark frame; checkpoints never overwrite frames needed by active readers."
    scope = [ref.Component("wal"), ref.State("wal_file")]
    holds_in = [ext.Regime {journal_mode = ["WAL"]}]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("wal2::test_wal_snapshot_isolation")
                impl.Symbol("walcksum::test_wal_frame_checksums")
            ]
        }
    ]
}

# --- Components, Interfaces & State ---

ael.Extern("os_vfs") {
    runtime = "os_kernel_filesystem"
    title = "OS VFS"
    statement = "Operating system filesystem, advisory file locks, shared memory, and fsync barriers."
}

ael.Component("compiler") {
    title = "Compiler"
    statement = "SQL tokenizer, Lemon parser, query planner, and VDBE bytecode generator."
    runtime = "caller_thread"
    uses = [ref.Component("vdbe")]
    forbids = [ref.Component("pager"), ref.Component("wal"), ref.Extern("os_vfs")]
    implements = [ref.Interface("c_api")]
}

ael.Component("vdbe") {
    title = "VDBE"
    statement = "Register-based Virtual Database Engine executing compiled bytecode programs row by row."
    runtime = "caller_thread"
    uses = [ref.Component("btree")]
    forbids = [ref.Extern("os_vfs")]
    implements = [ref.Interface("c_api")]
}

ael.Component("btree") {
    title = "B-Tree"
    statement = "Transactional B-tree and B+tree table/index storage over fixed-size database pages."
    runtime = "caller_thread"
    uses = [ref.Component("pager")]
    forbids = [ref.Extern("os_vfs")]
    implements = [ref.Interface("db_file_v3")]
}

ael.Component("pager") {
    title = "Pager"
    statement = "Page cache, rollback journal, crash recovery, and multi-process OS file locking."
    runtime = "caller_thread"
    uses = [ref.Component("wal"), ref.Extern("os_vfs"), ref.Interface("vfs_abi")]
    satisfies = [ref.Requirement("acid_transactions"), ref.Requirement("zero_config_embedded")]
    preserves = [ref.Invariant("atomic_commit_on_power_loss"), ref.Invariant("no_daemon_process"), ref.Invariant("single_writer_serialization")]
}

ael.Component("wal") {
    parent = ref.Component("pager")
    title = "WAL"
    statement = "Write-Ahead Log append path, shared-memory wal-index (-shm), snapshot read marks, and checkpointing."
    runtime = "caller_thread"
    uses = [ref.Extern("os_vfs"), ref.Interface("vfs_abi")]
    implements = [ref.Interface("wal_file_v1")]
    satisfies = [ref.Requirement("concurrent_readers_in_wal")]
    preserves = [ref.Invariant("atomic_commit_on_power_loss"), ref.Invariant("no_daemon_process"), ref.Invariant("wal_commit_durable"), ref.Invariant("wal_snapshot_isolation")]
}

ael.Interface("c_api") {
    mechanism = "api"
    title = "C API"
    statement = "Public C API (sqlite3_open_v2, sqlite3_prepare_v2, sqlite3_step, sqlite3_finalize)."
    compatibility = "Strict backward C API/ABI compatibility across 3.x releases."
}

ael.Interface("vfs_abi") {
    mechanism = "plugin"
    title = "VFS abi"
    statement = "Pluggable Virtual File System (sqlite3_vfs) abstracting OS file I/O, locking, time, and randomness."
    compatibility = "Versioned struct vtable (iVersion 1..3); enables deterministic crash-injection testing."
}

ext.FileFormat("db_file_v3") {
    min_reader_version = "3.0.0"
    title = "Db file v3"
    statement = "Single-file cross-platform SQLite3 B-tree page format."
    compatibility = "Stable binary format across endianness and architectures."
    preserves = [ref.Invariant("backward_compat_file_format")]
}

ext.FileFormat("wal_file_v1") {
    min_reader_version = "3.7.0"
    title = "WAL file v1"
    statement = "Append-only WAL frame log with cumulative checksums and salt values."
    compatibility = "Backward-compatible WAL v1 format."
}

ael.State("vdbe_bytecode") {
    owner = ref.Component("compiler")
    access = "shared_write"
    title = "VDBE bytecode"
    statement = "Compiled per-statement VDBE opcode program executed by sqlite3_step."
    guarantees = {
        durability = "None. Lost when the statement is finalized or the process exits."
        isolation = "Visible only to the statement that was compiled. No other statement or connection can see it."
    }
}

ael.State("page_cache") {
    owner = ref.Component("pager")
    access = "shared_write"
    derived_from = ref.State("db_file")
    title = "Page cache"
    statement = "Per-connection in-memory cache of clean and dirty database pages."
    description = "A connection drops its cached pages when the change counter in the file shows that another connection has committed."
    guarantees = {
        durability = "Lost on a crash. Uncommitted changes are gone, and committed pages are read from the database file again."
        isolation = "Visible only to its own connection, so no other connection sees its uncommitted pages."
        freshness = "Within a transaction it shows the database as of the transaction's start plus its own changes. The next transaction sees every commit made since."
    }
}

ael.State("db_file") {
    owner = ref.Component("pager")
    access = "shared_write"
    title = "Db file"
    statement = "Main database file consisting of fixed-size B-tree pages."
    guarantees = {
        durability = "Committed transactions survive a process crash. Whether they survive power loss depends on `synchronous`."
        isolation = "A reader never sees another connection's uncommitted changes."
    }
    preserves = [ref.Invariant("atomic_commit_on_power_loss")]
}

ael.State("wal_file") {
    owner = ref.Component("wal")
    access = "shared_write"
    title = "WAL file"
    statement = "Append-only WAL frame file (-wal) + shared-memory hash index (-shm) mapping page -> latest frame."
    guarantees = {
        durability = "Committed transactions survive a process crash. `wal_commit_durable` covers power loss."
        isolation = "A reader sees the commits that existed when its read began, and nothing later."
    }
    preserves = [ref.Invariant("wal_snapshot_isolation"), ref.Invariant("atomic_commit_on_power_loss"), ref.Invariant("wal_commit_durable")]
}

ael.State("file_lock") {
    owner = ref.Component("pager")
    access = "shared_write"
    title = "File lock"
    statement = "OS advisory lock ladder serializing concurrent multi-process writers in rollback mode."
    guarantees = {
        durability = "None. The locks of a process disappear when it exits or crashes, and another process can take them."
        isolation = "Every process sees a lock as soon as it is granted, so no two processes both see themselves as the writer."
    }
    phases = [
        ael.Phase("UNLOCKED")
        ael.Phase("SHARED")
        ael.Phase("RESERVED")
        ael.Phase("PENDING") {statement = "The writer is ready to commit and waits for readers to drain."}
        ael.Phase("EXCLUSIVE") {statement = "All readers have drained."}
    ]
    transitions = [
        ael.Transition { from = ref.Phase("UNLOCKED"), to = ref.Phase("SHARED"), via = [ref.Operation("sql_prepare_step")], condition = "begin read" }
        ael.Transition { from = ref.Phase("SHARED"), to = ref.Phase("RESERVED"), via = [ref.Operation("pager_commit")], condition = "begin write" }
        ael.Transition { from = ref.Phase("RESERVED"), to = ref.Phase("PENDING"), via = [ref.Operation("pager_commit")], condition = "ready to commit" }
        ael.Transition { from = ref.Phase("PENDING"), to = ref.Phase("EXCLUSIVE"), via = [ref.Operation("pager_commit")], condition = "readers drained" }
        ael.Transition { from = ref.Phase("EXCLUSIVE"), to = ref.Phase("UNLOCKED"), via = [ref.Operation("pager_commit")], condition = "commit/rollback complete" }
    ]
    preserves = [ref.Invariant("single_writer_serialization")]
}

# --- Operations, Flows & Active Reasoning ---

ael.Operation("sql_prepare_step") {
    owner = ref.Component("vdbe")
    exposed_on = ref.Interface("c_api")
    title = "SQL prepare step"
    statement = "Compile a SQL statement to VDBE bytecode and step through result rows or mutations."
    reads = [ref.State("vdbe_bytecode"), ref.State("page_cache"), ref.State("db_file"), ref.State("wal_file")]
    writes = [ref.State("vdbe_bytecode"), ref.State("page_cache"), ref.State("file_lock")]
    errors = {
        SQLITE_BUSY = "another connection holds an incompatible lock (caller retries or busy_timeout expires)"
        SQLITE_CONSTRAINT = "constraint violation; statement or transaction rolled back per ON CONFLICT clause"
        SQLITE_FULL = "disk full during page/WAL write; transaction rolled back safely"
    }
    satisfies = [ref.Requirement("acid_transactions"), ref.Requirement("zero_config_embedded")]
    binds = [
        impl.Bind {
            code = [
                impl.Symbol("prepare::sqlite3_prepare_v2")
                impl.Symbol("vdbeapi::sqlite3_step")
                impl.Symbol("vdbeapi::sqlite3_finalize")
            ]
        }
    ]
}

ael.Operation("pager_commit") {
    owner = ref.Component("pager")
    title = "Pager commit"
    statement = "Atomically persist dirty pages via either rollback journal or WAL append."
    reads = [ref.State("page_cache"), ref.State("file_lock")]
    writes = [ref.State("db_file"), ref.State("wal_file"), ref.State("file_lock")]
    effects = ["blocking", "io"]
    pre = ["connection holds RESERVED/EXCLUSIVE (rollback) or WAL write lock"]
    post = ["dirty pages written, and synced as synchronous requires, before locks are released"]
    errors = {
        SQLITE_IOERR = "I/O failure mid-commit; rollback journal or uncommitted WAL frames leave prior state intact"
    }
    preserves = [ref.Invariant("atomic_commit_on_power_loss"), ref.Invariant("wal_commit_durable"), ref.Invariant("single_writer_serialization")]
    binds = [
        impl.Bind {
            code = [
                impl.Symbol("pager::sqlite3PagerCommitPhaseOne")
                impl.Symbol("pager::sqlite3PagerCommitPhaseTwo")
            ]
        }
    ]
}

ael.Operation("wal_checkpoint") {
    owner = ref.Component("wal")
    title = "WAL checkpoint"
    statement = "Copy committed WAL frames back into main db_file up to the oldest active reader mark."
    reads = [ref.State("wal_file")]
    writes = [ref.State("db_file"), ref.State("wal_file")]
    effects = ["blocking", "io"]
    pre = ["journal_mode == WAL"]
    post = ["committed frames copied and synced into db_file without disturbing active reader snapshots"]
    errors = {
        SQLITE_BUSY = "active reader holds read mark preventing full/truncate checkpoint"
    }
    preserves = [ref.Invariant("wal_snapshot_isolation"), ref.Invariant("wal_commit_durable"), ref.Invariant("atomic_commit_on_power_loss")]
    binds = [
        impl.Bind {
            code = [
                impl.Symbol("wal::sqlite3WalCheckpoint")
                impl.Symbol("wal::walCheckpoint")
            ]
        }
    ]
}

ael.Flow("sql_execution_pipeline") {
    mode = "pipeline"
    title = "SQL execution pipeline"
    statement = "Compile SQL into VDBE bytecode, step through B-tree pages, and commit atomically via Pager."
    trigger = ref.Operation("sql_prepare_step")
    steps = [
        ael.Step {action = "1. compiler parses SQL, plans index/join strategy, and emits state.vdbe_bytecode"}
        ael.Step {run = ref.Operation("sql_prepare_step")}
        ael.Step {action = "3. btree reads/modifies pages through pager state.page_cache"}
        ael.Step {run = ref.Operation("pager_commit")}
    ]
    preserves = [ref.Invariant("atomic_commit_on_power_loss")]
}

ael.Flow("hot_journal_recovery") {
    mode = "recovery"
    title = "Hot journal recovery"
    statement = "Crash recovery path replaying an un-deleted rollback journal into db_file under EXCLUSIVE lock."
    trigger = "fault: first reader detects un-deleted rollback journal after crash/power loss"
    recovers = [ref.State("db_file")]
    steps = [
        ael.Step {action = "1. pager escalates state.file_lock to EXCLUSIVE"}
        ael.Step {action = "2. pager verifies journal header/checksums and replays original pre-image pages into state.db_file"}
        ael.Step {action = "3. pager fsyncs state.db_file and deletes/truncates the hot journal"}
        ael.Step {action = "4. normal reads resume from clean pre-crash state"}
    ]
    preserves = [ref.Invariant("atomic_commit_on_power_loss")]
}

ael.Decision("wal_uses_shared_memory_index") {
    title = "WAL uses shared memory index"
    statement = "Use a memory-mapped -shm wal-index file alongside -wal for O(1) page-to-frame lookup across processes."
    rationale = "Avoids linear WAL scans on every page read without introducing a background daemon process."
    rejected_alternatives = {
        background_coordinator = "Violates invariant.no_daemon_process and requirement.zero_config_embedded."
        linear_wal_scan = "Degrades read latency proportionally to uncheckpointed WAL size."
    }
    affects = [ref.Component("wal"), ref.State("wal_file")]
    assumes = [ref.Assumption("posix_locks_honored")]
}

ael.Assumption("fsync_is_durable") {
    title = "fsync is durable"
    statement = "OS xSync/fsync flushes written pages past volatile disk write caches before returning."
    if_broken = "Power loss can corrupt the database or lose committed transactions even under synchronous=FULL."
}

ael.Assumption("posix_locks_honored") {
    title = "POSIX locks honored"
    statement = "All processes accessing the database file honor POSIX/OS locks on a local filesystem (not broken NFS locking)."
    if_broken = "Concurrent processes can overwrite each other's pages, corrupting state.db_file."
}

# --- Implementation Bindings ---
