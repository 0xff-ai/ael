pub fn outer(flag: bool) {
    if !flag {
        let f = || {
            // @ael-label inner
            work();
        };
        f();
    }
}
