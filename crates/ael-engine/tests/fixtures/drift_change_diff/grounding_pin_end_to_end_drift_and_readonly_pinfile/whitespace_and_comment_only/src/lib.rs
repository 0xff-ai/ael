pub fn process(x: i32) -> i32 {
    // comment only

    x   +   1
}

pub fn enforce_invariant(flag: bool) -> i32 {
    // @ael-label safety_barrier
    if flag {
        1
    } else {
        0
    }
}
