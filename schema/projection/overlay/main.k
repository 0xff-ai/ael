"""Edits to an in-memory copy of the architecture."""
import ael

schema Add:
    entity: ael.Entity

schema Remove[target: ael.Ref]:
    key: ael.Ref = target

schema Patch[target: ael.Ref]:
    key: ael.Ref = target
    title?: str
    statement?: str
    description?: str
    rationale?: str
    parent?: ael.ComponentRef
    uses?: [ael.ComponentRef | ael.Use]
    forbids?: [ael.ComponentRef | ael.Forbid]
    implements?: [ael.InterfaceRef]
    consumes?: [ael.InterfaceRef]
    preserves?: [ael.InvariantRef]
    satisfies?: [ael.RequirementRef]

    check:
        len(title.strip()) > 0 if title is not Undefined and title is not None
        len(statement.strip()) > 0 if statement is not Undefined and statement is not None
