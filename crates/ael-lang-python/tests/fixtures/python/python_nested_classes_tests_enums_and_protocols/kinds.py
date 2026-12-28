import enum
import typing as t
from dataclasses import dataclass

class Color(enum.Enum):
    RED = 1

class Level(int, enum.IntEnum):
    LOW = 1

class Reader(t.Protocol[T]):
    def read(self) -> bytes: ...

class Plain(metaclass=Meta):
    pass

@dataclass
class Point:
    x: int
