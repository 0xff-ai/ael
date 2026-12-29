import ael

schema Regime(ael.Regime):
    """
    Settings an AEL guarantee can depend on.

    Attributes
    ----------
    daemon : list[str], optional
        Whether commands may use a background daemon. `--no-daemon` or AEL_NO_DAEMON disables it.
    """
    daemon?: ["enabled" | "disabled"]
