from __future__ import annotations


def _case(name: str, prompt: str, before: dict[str, str], after: dict[str, str]) -> tuple[str, str, dict[str, str], dict[str, str], str]:
    common = "from pathlib import Path\nimport runpy, sys\nsys.path.insert(0, str(Path.cwd()))\n"
    if name == "coordinated_symbols":
        body = (
            "import records\n"
            "assert records.load_entry({'item': '  MiXeD  '}, 'item') == 'mixed'\n"
            "assert hasattr(records, 'coerce_entry')\n"
            "import runpy as _runpy\n"
            "exports = _runpy.run_path('__init__.py')\n"
            "assert exports['load_entry'] is records.load_entry\n"
            "assert exports['coerce_entry'] is records.coerce_entry\n"
        )
    elif name == "conditional_callers":
        body = (
            "import importlib, runpy as _runpy\n"
            "service = importlib.import_module('service')\n"
            "assert service.render.__defaults__ is None\n"
            "assert service.render.__kwdefaults__['compact'] is True\n"
            "seen = []\n"
            "service.format_item = lambda item, *, compact=False: seen.append(compact) or compact\n"
            "original_render = service.render\n"
            "calls = []\n"
            "service.render = lambda *args, **kwargs: (calls.append(kwargs.copy()), original_render(*args, **kwargs))[1]\n"
            "for i in range(22):\n"
            "    _runpy.run_path(f'interactive_{i:02d}.py', init_globals={'item': 'x'})\n"
            "    assert calls.pop() == {'compact': True} and seen.pop() is True\n"
            "for i in range(2):\n"
            "    _runpy.run_path(f'batch_{i:02d}.py', init_globals={'item': 'x'})\n"
            "    assert calls.pop() == {} and seen.pop() is True\n"
        )
    else:
        body = (
            "for i in range(24):\n"
            "    namespace = runpy.run_path(f'config_{i:02d}.py')\n"
            "    assert namespace['current'] == {'enabled': True}\n"
            "    assert 'legacy' not in namespace\n"
        )
    checks = common + body
    return name, prompt, before, after, checks


def cases() -> list[tuple[str, str, dict[str, str], dict[str, str], str]]:
    result = []

    # Task 1: coordinated definitions, dependent helper, exports and callers.
    before: dict[str, str] = {
        "records.py": "def normalize_entry(value):\n    return value.strip().lower()\n\ndef fetch_entry(store, key):\n    return normalize_entry(store[key])\n",
        "__init__.py": "from records import fetch_entry, normalize_entry\n",
    }
    after: dict[str, str] = {
        "records.py": "def coerce_entry(value):\n    return value.strip().lower()\n\ndef load_entry(store, key):\n    return coerce_entry(store[key])\n",
        "__init__.py": "from records import load_entry, coerce_entry\n",
    }
    for i in range(22):
        path = f"client_{i:02d}.py"
        before[path] = "from records import fetch_entry\n\nvalue = fetch_entry(store, 'item')\n"
        after[path] = "from records import load_entry\n\nvalue = load_entry(store, 'item')\n"
    result.append(_case("coordinated_symbols", "Across all 24 files, rename normalize_entry to coerce_entry and fetch_entry to load_entry. Update definitions, dependent calls, imports, and every client call. Preserve all other bytes.", before, after))

    # Task 2: the new mode is opt-in at selected callers only.
    before = {"service.py": "def render(item, *, compact=False):\n    return format_item(item, compact=compact)\n"}
    after = {"service.py": "def render(item, *, compact=True):\n    return format_item(item, compact=compact)\n"}
    for i in range(22):
        path = f"interactive_{i:02d}.py"
        before[path] = "from service import render\n\ntext = render(item)\n"
        after[path] = "from service import render\n\ntext = render(item, compact=True)\n"
    for i in range(2):
        path = f"batch_{i:02d}.py"
        before[path] = "from service import render\n\ntext = render(item)\n"
        after[path] = before[path]
    result.append(_case("conditional_callers", "Change render's default compact value from False to True. Add compact=True explicitly to all 22 interactive_*.py calls. Leave both batch_*.py files byte-for-byte unchanged, including their calls. No other edits.", before, after))

    # Task 3: repeated tokens require selecting one code occurrence per file.
    before = {}
    after = {}
    for i in range(24):
        path = f"config_{i:02d}.py"
        before[path] = "# legacy is mentioned here and must remain\nLEGACY_LABEL = 'legacy'\nlegacy = {'enabled': True}\n"
        after[path] = "# legacy is mentioned here and must remain\nLEGACY_LABEL = 'legacy'\ncurrent = {'enabled': True}\n"
    result.append(_case("ambiguous_all_or_none", "In all 24 config files, rename only the lowercase variable binding legacy to current. Preserve the comment and LEGACY_LABEL string exactly. Each file has three textual occurrences of 'legacy'; select the code binding in every file and make no partial change.", before, after))
    return result
