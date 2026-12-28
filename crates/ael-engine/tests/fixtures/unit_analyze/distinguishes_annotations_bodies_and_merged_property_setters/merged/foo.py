class Foo:
    @property
    def val(self):
        return self._v

    @val.setter
    def val(self, v):
        self._v = v + 1
