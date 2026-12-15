"""Large, deterministic repository migration fixtures for the rnav benchmark."""


def cases():
    """Yield (name, prompt, before, after, checks) fixture tuples."""
    before = {"transport.py": 'def fetch(url, retries=3):\n    return (url, retries)\n'}
    after = {"transport.py": 'def fetch(url, *, retries=3, timeout=10):\n    return (url, retries, timeout)\n'}
    for i in range(24):
        path = f"clients/client_{i:02}.py"
        retry = i % 7 + 1
        if i % 3 == 0:
            old = f'import transport as net\n\ndef run():\n    return net.fetch("u{i}", {retry})\n'
            new = f'import transport as net\n\ndef run():\n    return net.fetch("u{i}", retries={retry})\n'
        elif i % 3 == 1:
            old = f'from transport import fetch as load\n\ndef run():\n    return load("u{i}", {retry})\n'
            new = f'from transport import fetch as load\n\ndef run():\n    return load("u{i}", retries={retry})\n'
        else:
            old = f'from transport import fetch\n\ndef run():\n    return fetch("u{i}", {retry})\n'
            new = f'from transport import fetch\n\ndef run():\n    return fetch("u{i}", retries={retry})\n'
        before[path] = old
        after[path] = new
    # Same spelling, unrelated binding: leave its positional API alone.
    distractor = 'def fetch(url, retries):\n    return ("local", url, retries)\n\ndef run():\n    return fetch("x", 9)\n'
    before["clients/distractor.py"] = distractor
    after["clients/distractor.py"] = distractor
    check1 = '''import importlib.util, pathlib, sys
root = pathlib.Path.cwd()
sys.path.insert(0, str(root))
import transport
assert transport.fetch("a") == ("a", 3, 10)
assert transport.fetch("b", retries=5, timeout=2) == ("b", 5, 2)
for i in range(24):
    spec = importlib.util.spec_from_file_location(f"client_{i}", root / "clients" / f"client_{i:02}.py")
    mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod)
    assert mod.run() == (f"u{i}", i % 7 + 1, 10)
spec = importlib.util.spec_from_file_location("distractor", root / "clients/distractor.py")
mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod)
assert mod.run() == ("local", "x", 9)
'''
    yield ("keyword_only_signature_migration",
           "In transport.py, change fetch to accept url positionally and retries and timeout as keyword-only parameters, with defaults 3 and 10. Its return value must become (url, retries, timeout). Update every client_00.py through client_23.py call to pass its existing retry value using the keyword retries=, preserving its import alias and URL. Do not alter clients/distractor.py: its fetch is a separate local function with a different binding. Keep files and formatting otherwise byte-for-byte unchanged.",
           before, after, check1)

    before = {"legacy.py": 'def normalize(value):\n    return value.strip().lower()\n\ndef summarize(values):\n    return ",".join(normalize(v) for v in values)\n'}
    after = {"textkit/__init__.py": 'from .normalize import normalize\nfrom .summary import summarize\n\n__all__ = ["normalize", "summarize"]\n',
             "textkit/normalize.py": 'def normalize(value):\n    return value.strip().lower()\n',
             "textkit/summary.py": 'from .normalize import normalize\n\ndef summarize(values):\n    return ",".join(normalize(v) for v in values)\n'}
    # Migrate 20 production modules, preserving their local aliases and behavior.
    for i in range(20):
        path = f"app/worker_{i:02}.py"
        sym = "normalize" if i % 2 == 0 else "summarize"
        alias = f"op_{i}"
        old = f"from legacy import {sym} as {alias}\n\ndef run(value):\n    return {alias}(value)\n"
        new = f"from textkit.{ 'normalize' if sym == 'normalize' else 'summary'} import {sym} as {alias}\n\ndef run(value):\n    return {alias}(value)\n"
        before[path] = old; after[path] = new
    # Tests migrate imports; JSON job config migrates its dotted entry point.
    for i, sym in enumerate(("normalize", "summarize", "normalize")):
        path = f"tests/test_text_{i}.py"
        module = "normalize" if sym == "normalize" else "summary"
        arg = '"  Hi "' if sym == "normalize" else '[" A ", "B "]'
        expected = '"hi"' if sym == "normalize" else '"a,b"'
        content_old = f"from legacy import {sym}\n\ndef test_value():\n    assert {sym}({arg}) == {expected}\n"
        content_new = f"from textkit.{module} import {sym}\n\ndef test_value():\n    assert {sym}({arg}) == {expected}\n"
        before[path] = content_old; after[path] = content_new
    before["jobs/clean.json"] = '{"handler":"legacy.normalize","sample":"  Hi "}\n'
    after["jobs/clean.json"] = '{"handler":"textkit.normalize.normalize","sample":"  Hi "}\n'
    before["jobs/report.json"] = '{"handler":"legacy.summarize","sample":[" A ","B "]}\n'
    after["jobs/report.json"] = '{"handler":"textkit.summary.summarize","sample":[" A ","B "]}\n'
    check2 = '''import importlib, importlib.util, json, pathlib, sys
root = pathlib.Path.cwd(); sys.path.insert(0, str(root))
from textkit.normalize import normalize
from textkit.summary import summarize
import textkit
assert textkit.__all__ == ["normalize", "summarize"]
assert textkit.normalize is normalize and textkit.summarize is summarize
assert not (root / "legacy.py").exists()
assert normalize("  Hi ") == "hi"
assert summarize([" A ", "B "]) == "a,b"
for i in range(20):
    spec = importlib.util.spec_from_file_location(f"worker_{i}", root / "app" / f"worker_{i:02}.py")
    mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod)
    value = "  Hi " if i % 2 == 0 else [" A ", "B "]
    assert mod.run(value) == ("hi" if i % 2 == 0 else "a,b")
for name, result in (("clean", "hi"), ("report", "a,b")):
    job = json.loads((root / "jobs" / f"{name}.json").read_text())
    module_name, function_name = job["handler"].rsplit(".", 1)
    fn = getattr(importlib.import_module(module_name), function_name)
    assert fn(job["sample"]) == result
for path in (root / "tests").glob("test_text_*.py"):
    ns = {}; exec(path.read_text(), ns)
    ns["test_value"]()
'''
    yield ("split_module_structural_migration",
           "Replace legacy.py with the textkit package: textkit/normalize.py defines normalize(value) as the existing strip-and-lower implementation; textkit/summary.py imports normalize and defines summarize(values) with the existing comma-join behavior; textkit/__init__.py re-exports both names and sets __all__ to [\"normalize\", \"summarize\"]. Migrate worker_00.py through worker_19.py and all three test modules from legacy imports to the matching textkit submodule, preserving aliases and bodies. Update both JSON handler strings to the fully qualified new function paths, leaving all other JSON bytes intact. Remove legacy.py. Make no unrelated edits.",
           before, after, check2)
