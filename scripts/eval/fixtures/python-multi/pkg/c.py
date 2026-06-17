from pkg.lib import compute


def run_c():
    total = 0
    for i in range(3):
        total += compute(i)
    return total