import asyncio
from pkg.lib import fetch


def run():
    return asyncio.run(fetch(5))