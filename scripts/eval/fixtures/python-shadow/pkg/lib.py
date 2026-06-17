def compute(x):
    return x * 2


def shadow_param(compute):
    # `compute` here is a parameter name shadowing the global
    return compute + 1


def shadow_local():
    compute = 99  # local var named compute, NOT the global
    return compute + 1