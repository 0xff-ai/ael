import pytest

@pytest.fixture
def app():
    return 1

def test_ok(app):
    pass
