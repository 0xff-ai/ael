func outer(flag):
	if flag:
		var f = func():
			# @ael-label inner
			work()
		f.call()
