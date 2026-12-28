class Model:
    class Meta:
        ordering = ['id']

        def label(self):
            return 'x'

    class _Private:
        def run(self):
            pass

def factory():
    class Local:
        pass
    return Local
