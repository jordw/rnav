from pkg.lib import compute


def run():
    # rename should NOT rewrite the literal "compute" inside strings
    label = "compute called once"
    other = 'compute appears in single quotes too'
    return label + " " + other + " result=" + str(compute(5))