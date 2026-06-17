from pkg.lib import compute, shadow_param, shadow_local


def run():
    a = compute(5)
    b = shadow_param(7)
    c = shadow_local()
    return a + b + c