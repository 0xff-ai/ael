//! Process-level allocator and Rayon thread-pool bootstrap for CLI and daemon runs.

#[cfg(any(unix, windows))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// mimalloc defaults `mi_option_arena_eager_commit` (option 4 in mimalloc v2/v3) to 2, which
// eagerly commits 1 GiB arenas on Linux overcommit systems and inflates short-lived CLI peak RSS
// by ~140 MiB. Setting the default to 0 before mimalloc's own `constructor(101)` attaches keeps
// peak RSS below glibc and cuts kernel fault time while still honoring `MIMALLOC_ARENA_EAGER_COMMIT`.
//
// `libmimalloc-sys` 0.1.49 omits `mi_option_arena_eager_commit` even behind its `extended` feature
// (which would also pull in `cty`), so we bind `mi_option_set_default` directly and verify both
// the mimalloc v2 major version and effective option value in unit tests below.
#[cfg(target_os = "linux")]
mod mimalloc_init {
    pub(super) const MI_OPTION_ARENA_EAGER_COMMIT: std::ffi::c_int = 4;

    // SAFETY: These symbols are exported by the linked `libmimalloc-sys` v2 C library with
    // matching C scalar signatures (`int`/`long`, no pointer arguments).
    unsafe extern "C" {
        fn mi_option_set_default(option: std::ffi::c_int, value: std::ffi::c_long);
        #[cfg(test)]
        pub(super) fn mi_option_get(option: std::ffi::c_int) -> std::ffi::c_long;
        #[cfg(test)]
        pub(super) fn mi_version() -> std::ffi::c_int;
    }

    extern "C" fn configure_mimalloc_defaults() {
        // SAFETY: `mi_option_set_default` only updates a static option table entry (`UNINIT`
        // default) with no heap allocations; running in `.init_array.00100` executes before
        // mimalloc's `mi_process_attach` (`constructor(101)`).
        unsafe {
            mi_option_set_default(MI_OPTION_ARENA_EAGER_COMMIT, 0);
        }
    }

    // SAFETY: `.init_array.00100` on ELF Linux holds function pointers invoked by the dynamic
    // loader before `main` and before mimalloc's `constructor(101)` priority; `INIT` has the
    // required `extern "C" fn()` ABI and `configure_mimalloc_defaults` performs no allocation.
    #[used]
    #[unsafe(link_section = ".init_array.00100")]
    static INIT: extern "C" fn() = configure_mimalloc_defaults;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RayonMode {
    Cli,
    Daemon,
}

fn default_rayon_threads(avail: usize, mode: RayonMode) -> usize {
    match mode {
        RayonMode::Cli => avail.clamp(1, 8),
        RayonMode::Daemon => (avail / 2).clamp(1, 4),
    }
}

/// Configure Rayon's global thread pool lazily for in-process indexing or daemon mode.
///
/// Honors `RAYON_NUM_THREADS` verbatim when set in the environment; otherwise caps default
/// parallelism so CLI runs and background daemons stay respectful on high-core hosts.
pub(crate) fn configure_rayon(mode: RayonMode) {
    if std::env::var_os("RAYON_NUM_THREADS").is_some_and(|value| !value.is_empty()) {
        return;
    }
    let avail = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(default_rayon_threads(avail, mode))
        .build_global();
}

#[cfg(test)]
mod tests {
    use super::{RayonMode, default_rayon_threads};

    #[test]
    fn default_rayon_threads_caps_cli_and_daemon_parallelism() {
        assert_eq!(default_rayon_threads(1, RayonMode::Cli), 1);
        assert_eq!(default_rayon_threads(4, RayonMode::Cli), 4);
        assert_eq!(default_rayon_threads(8, RayonMode::Cli), 8);
        assert_eq!(default_rayon_threads(24, RayonMode::Cli), 8);

        assert_eq!(default_rayon_threads(1, RayonMode::Daemon), 1);
        assert_eq!(default_rayon_threads(2, RayonMode::Daemon), 1);
        assert_eq!(default_rayon_threads(4, RayonMode::Daemon), 2);
        assert_eq!(default_rayon_threads(6, RayonMode::Daemon), 3);
        assert_eq!(default_rayon_threads(8, RayonMode::Daemon), 4);
        assert_eq!(default_rayon_threads(24, RayonMode::Daemon), 4);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mimalloc_init_disables_arena_eager_commit_on_v2() {
        // SAFETY: `mi_version` is a read-only mimalloc C symbol linked via the global `MiMalloc`
        // allocator with no preconditions or pointer arguments.
        let version = unsafe { super::mimalloc_init::mi_version() };
        assert!(
            matches!(version, 200..300 | 20_000..30_000),
            "expected mimalloc v2 when relying on mi_option_arena_eager_commit == 4, got {version}"
        );
        if std::env::var_os("MIMALLOC_ARENA_EAGER_COMMIT").is_none() {
            // SAFETY: `mi_version()` above confirmed mimalloc v2, where option 4 is
            // `mi_option_arena_eager_commit`; `mi_option_get` is read-only and takes a plain int.
            let value = unsafe {
                super::mimalloc_init::mi_option_get(
                    super::mimalloc_init::MI_OPTION_ARENA_EAGER_COMMIT,
                )
            };
            assert_eq!(
                value, 0,
                "expected `.init_array.00100` hook to disable arena eager commit by default"
            );
        }
    }
}
