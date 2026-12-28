from typing import TYPE_CHECKING as TC
def f(TC):
 if TC: import a
def g():
 if TC: import b
 TC=True
class C:
 TC=True
 if TC: import c
 def method(self):
  if TC: import d
if TC: import e