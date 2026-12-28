pub fn run(x: i32) -> i32 {
    x * 2
}

fn guard(x: i32) -> i32 {
    // @ael-label guard
    if x < 0 {
        return 0;
    }
    x
}
