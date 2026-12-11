import ael

schema AelOp[comp: ael.ComponentRef, slug: str](ael.Operation):
    """Operation specialization capturing AEL execution context, determinism, WASI portability, and fail-closed trust boundaries."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "ael_op"
    runtime_context: "pure_sync" | "kcl_eval" | "ast_parallel" | "git_io" | "daemon_async" | "hook_gate" | "wasi_browser" | "cli_wrapper"
    determinism: "deterministic" | "io_bounded" | "external_state" = "deterministic"
    wasi_compatible?: bool
    trust_boundary?: "spec_readonly" | "symlink_containment" | "host_header_csrf" | "import_isolation" | "kcl_timeout" | "hook_escape" | "path_redaction"
    fail_closed_behavior?: str
    exit_codes?: [int]

    check:
        (fail_closed_behavior and len(fail_closed_behavior) > 0) if trust_boundary, "operations guarding a trust_boundary must declare fail_closed_behavior"
        (runtime_context in ["pure_sync", "kcl_eval", "wasi_browser"]) if wasi_compatible == True, "wasi_compatible operations must use pure_sync, kcl_eval, or wasi_browser runtime_context"

schema AelContract[slug: str](ael.Interface):
    """Interface specialization capturing AEL boundary surfaces, schema sync gates, and compatibility contracts."""
    id = slug
    subtype = "ael_contract"
    contract_surface: "rust_api" | "kcl_ontology" | "lockfile_json" | "uds_rpc" | "http_api" | "wasm_bundle" | "cli_exit_codes" | "hook_protocol"
    schema_synced: bool = False
    sync_gate?: str
    backwards_compat: str

    check:
        (sync_gate and len(sync_gate) > 0) if schema_synced, "schema_synced interfaces must declare sync_gate"
        len(backwards_compat) > 0, "AelContract must declare backwards_compat"

schema AelState[comp: ael.ComponentRef, slug: str](ael.State):
    """State specialization enforcing Unix filesystem containment on disk-backed state."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "ael_state"
    fs_containment?: "dir_fd_nofollow" | "xdg_outside_worktree" | "uid_0700_runtime" | "temp_atomic_rename"
    containment_note?: str

    check:
        (fs_containment and containment_note and len(containment_note) > 0) if persistence == "disk", "disk-backed AelState must declare fs_containment and containment_note"

schema AelConfig[comp: ael.ComponentRef, slug: str](ael.Config):
    """Config specialization tying environment variables, flags, and manifest keys to trust-boundary notes."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "ael_config"
    env_or_flag: str
    trust_sensitive: bool = False
    security_note?: str

    check:
        len(env_or_flag) > 0, "AelConfig must declare env_or_flag"
        (security_note and len(security_note) > 0) if trust_sensitive, "trust_sensitive AelConfig must declare security_note"
