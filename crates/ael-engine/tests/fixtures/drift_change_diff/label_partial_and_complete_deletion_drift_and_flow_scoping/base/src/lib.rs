pub fn guard_a(ok: bool) -> i32 {
    // @ael-label safety_gate
    if ok { 1 } else { 0 }
}

pub fn guard_b(ok: bool) -> i32 {
    // @ael-label safety_gate
    if ok { 1 } else { 0 }
}
