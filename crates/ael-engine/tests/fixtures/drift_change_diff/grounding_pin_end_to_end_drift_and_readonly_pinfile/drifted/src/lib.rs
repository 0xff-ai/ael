pub fn process(x: i64) -> i64 {
    x + 2
}

pub fn enforce_invariant(flag: bool) -> i32 {
    // @ael-label safety_barrier
    if flag {
        42
    } else {
        0
    }
}
