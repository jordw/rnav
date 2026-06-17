from pkg.box import Box


def run():
    b = Box.make(3)
    s = Box.add(2, 4)
    return b.value() + s