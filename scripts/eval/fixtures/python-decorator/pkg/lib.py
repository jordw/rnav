import functools


def log(fn):
    @functools.wraps(fn)
    def w(*a, **k):
        return fn(*a, **k)
    return w


def cached(fn):
    cache = {}

    @functools.wraps(fn)
    def w(x):
        if x not in cache:
            cache[x] = fn(x)
        return cache[x]
    return w


@cached
@log
def compute(x):
    return x * 2