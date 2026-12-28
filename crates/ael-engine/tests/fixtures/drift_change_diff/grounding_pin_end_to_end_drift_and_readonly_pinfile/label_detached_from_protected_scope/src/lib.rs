pub fn process(x: i32) -> i32 {
    x + 1
}

pub fn enforce_invariant(flag: bool) -> i32 {
    let _ = flag;
    0
}
// @ael-label safety_barrier
