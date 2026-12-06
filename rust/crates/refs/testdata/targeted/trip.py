x = '''a\'''b''' + y
z = f'a\{x}b' + f"""q{y}""""" + w
v = f'{a!r:>{w}}' + f'{a!=b}'
