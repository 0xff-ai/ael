func outer(flag):
	if not flag:
		var f = func():
			# @ael-label inner
			work()
		f.call()
