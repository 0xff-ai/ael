import datetime
import ael
_stamp = datetime.now()
ael.Component("clock") { title = "Clock", statement = _stamp }
