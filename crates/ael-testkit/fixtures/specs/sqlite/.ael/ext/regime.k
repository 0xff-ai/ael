"""Settings that decide which SQLite guarantees hold."""
import ael

schema Regime(ael.Regime):
    """
    PRAGMA settings a SQLite guarantee can depend on.

    Attributes
    ----------
    journal_mode : list[str], optional
        How a commit is made atomic: a rollback journal, a write-ahead log, or neither.
    synchronous : list[str], optional
        How often SQLite calls fsync during commits and checkpoints.
    """
    journal_mode?: ["DELETE" | "TRUNCATE" | "PERSIST" | "MEMORY" | "WAL" | "OFF"]
    synchronous?: ["OFF" | "NORMAL" | "FULL" | "EXTRA"]
