def route():
    return 1


def verify_jwt():
    from ..secret import leak
    return leak()
