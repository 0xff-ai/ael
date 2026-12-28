const OTHER: i32 = 1;
static F: fn() = || {
    // @ael-label anon
    other();
};
