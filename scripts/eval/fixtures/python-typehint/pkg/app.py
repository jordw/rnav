from pkg.types import Counter


def make() -> Counter:
    return Counter(5)


def show(c: Counter) -> Counter:
    return c


def run() -> int:
    c: Counter = make()
    show(c)
    return c.value()