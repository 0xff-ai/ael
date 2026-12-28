import pytest

@pytest.fixture
def app():
    return 1

def helper():
    return 2

def test_ok(app):
    pass

class Helper:
    def build(self):
        pass
    def test_smoke(self):
        pass
