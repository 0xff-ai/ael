import typing as t
from typing import TYPE_CHECKING
if TYPE_CHECKING:
    from subprocess import Popen
    from internal.secret import hidden
if t.TYPE_CHECKING:
    import subprocess
    from internal.secret import Task
else:
    import subprocess as runtime
