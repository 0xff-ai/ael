import ael

schema GuardedOp[_owner: ael.ComponentRef, _id: str](ael.Operation):
    id = "${_owner.id}::${_id}"
    component = _owner
    sla_tier: str
