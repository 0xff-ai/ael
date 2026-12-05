"""Redis-specific AEL extensions and compile-time checks."""
import ael

schema RedisCommand[comp: ael.ComponentRef, slug: str](ael.Operation):
    """A Redis command or command family executed on the main event loop."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype: str = "redis_command"
    arity: int
    flags: [str] = []
    acl: [str] = []
    propagates: bool = "write" in flags

    check:
        not ("write" in flags and "readonly" in flags), "command cannot be both write and readonly"
        not ("write" in flags and not propagates and "no_prop_ok" not in flags), "write command must propagate to AOF/replicas unless marked no_prop_ok"

schema RedisConfig[comp: ael.ComponentRef, slug: str](ael.Config):
    """A redis.conf directive with runtime-mutability semantics."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype: str = "redis_config"
    runtime_mutable: bool = True
