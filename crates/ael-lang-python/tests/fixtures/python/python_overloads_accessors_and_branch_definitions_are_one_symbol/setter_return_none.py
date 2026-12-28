import sys
from typing import overload

class App:
    @overload
    def template_filter(self, name: int) -> int: ...
    @overload
    def template_filter(self, name: str) -> str: ...
    def template_filter(self, name=None):
        return name

    @property
    def size(self) -> int:
        return 1

    @size.setter
    def size(self, value: int) -> None:
        return None

if sys.version_info >= (3, 11):
    def now():
        return 1
else:
    def now():
        return 2

try:
    from fast import parse
except ImportError:
    def parse(text):
        return text

def later():
    pass

def later():
    return 1
