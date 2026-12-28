class App:
    @property
    def size(self) -> int:
        return 1

    def unrelated(self) -> int:
        return 42

    @size.setter
    def size(self, value: int) -> None:
        pass
