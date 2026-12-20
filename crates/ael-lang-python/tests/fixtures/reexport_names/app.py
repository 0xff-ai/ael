from pkg import Gadget
from pkg import sub
from pkg.conf import Config
import pkg.whole as whole

def run():
    sub.Foo()
    Config.load()
    print(whole)
    return Gadget()
