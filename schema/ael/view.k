"""Views — Selections of entities (`Slice`).

A view cuts across the four facets (Intent, Architecture, Behavior, Reasoning) and states nothing about the system that
its members do not state.
"""

schema Slice[_id: str](Entity):
    """One capability from end to end, across components: the entities to know before changing it.

    A slice owns nothing, restricts nothing and grants nothing. Adding, editing or removing one never changes the result
    of a rule. No other entity can refer to it.

    `ael inspect slice.<id>` lists the members, the components that they cross, and the entities one reference away from
    them that `members` leaves out.

    Examples
    --------
    ```kcl
    ael.Slice("checkpointing") {
        title = "Checkpointing"
        statement = "Moves committed frames from the WAL into the database file."
        members = [
            ref.Flow("wal_checkpoint")
            ref.Operation("checkpoint")
            ref.State("wal_file")
            ref.Invariant("wal_commit_durable")
        ]
    }
    ```
    """
    id = _id
    kind = "slice"
    members: [Ref] # Non-empty list of distinct entities of any kind except `Slice`.

    check:
        len(members) > 0, "Slices must declare at least one member"
