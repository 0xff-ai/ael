"""Settings that decide which Redis guarantees hold."""
import ael

schema Regime(ael.Regime):
    """
    redis.conf directives a Redis guarantee can depend on.

    Attributes
    ----------
    appendfsync : list[str], optional
        When writes appended to the AOF are fsynced to disk.
    """
    appendfsync?: ["always" | "everysec" | "no"]
