package p
func outer(flag bool) {
	if !flag {
		f := func() {
			// @ael-label inner
			work()
		}
		f()
	}
}
