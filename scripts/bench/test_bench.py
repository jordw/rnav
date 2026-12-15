"""Offline regression tests. No external repositories or model credentials needed."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

bench = runpy.run_path(str(Path(__file__).resolve().parents[1] / "rnav-bench"))


def simulated_codex():
    if "--version" in sys.argv:
        print("simulated")
        return
    prompt = sys.stdin.read()
    if "timeout-test" in prompt:
        time.sleep(20)
    src = Path("tokio/src/sync/rwlock.rs")
    assert "= 10;" in src.read_text()
    assert Path(os.environ["RNAV_HOME"]).is_dir()
    src.write_text(src.read_text().replace("= 10;", "= 12;"))
    command = "sed"
    if prompt.startswith("Use the Python"):
        assert Path(os.environ["PYTHONPATH"], "rnav", "__init__.py").exists()
        command = "from rnav import Repo"
    elif prompt.startswith("Use rnav"):
        command = "rnav commit replace"
    elif prompt.startswith("Use ripgrep"):
        command = "rg MAX_READS"
        Path("extra").write_text("unwanted")
    item = dict(type="command_execution", id="tool-1", command=command)
    for kind in ["item.started", "item.completed"]:
        print(json.dumps(dict(type=kind, item=item)))
    print(json.dumps(dict(type="turn.completed", usage=dict(input_tokens=100, cached_input_tokens=20, output_tokens=10))))
    Path(sys.argv[sys.argv.index("--output-last-message") + 1]).write_text("Done")


real_popen = subprocess.Popen


def offline(cmd, *args, **kwargs):
    if cmd == ["rnav", "version"]:
        cmd = [sys.executable, "-c", "print('rnav simulated')"]
    if cmd[0] == "codex":
        cmd = [sys.executable, str(Path(__file__).resolve()), "simulate", *cmd[1:]]
    return real_popen(cmd, *args, **kwargs)


class Benchmark(unittest.TestCase):
    def test_compact_guide(self):
        prompt = bench["prompt"]
        for task in bench["TASKS"]:
            for profile in ("baseline", "optimized"):
                self.assertEqual(prompt(task, profile, "full"), prompt(task, profile))
            short = prompt(task, "rnav")
            full = prompt(task, "rnav", "full")
            self.assertIn(task.prompt, short)
            self.assertLess(len(short.encode()), len(full.encode()) * 0.21)
            self.assertIn("--verify", short)

    def test_grader(self):
        task = bench["Task"]("rust-change", "", "Foo", "Bar", "one.rs")
        path = task.answer
        before = {path: (420, b"Foo"), "two.rs": (420, b"Foo")}
        after = dict(before)
        after[path] = (420, b"Bar")
        grade = bench["grade"]
        self.assertTrue(grade(task, before, after, "")["passed"])
        self.assertFalse(grade(task, before, before, "")["passed"])
        after["two.rs"] = (420, b"Bar")
        self.assertEqual(grade(task, before, after, "")["extra"], ["two.rs"])
        trace = bench["Task"]("rust-trace", "", "Bar", scope="one.rs")
        self.assertTrue(grade(trace, {path: after[path]}, {path: after[path]}, path)["passed"])
        self.assertFalse(grade(trace, {path: after[path]}, {path: after[path]}, "other")["passed"])

    def test_usage(self):
        metrics = bench["metrics"]
        self.assertIsNone(metrics([], None)["usd"])
        turns = [{"type": "turn.completed", "usage": {"input_tokens": 30, "output_tokens": 5}}] * 2
        self.assertEqual(metrics(turns, None)["input"], 60)
        self.assertIsNone(metrics(turns, None)["usd"])

    @patch("subprocess.Popen", offline)
    def test_timeout(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            args = type("Args", (), dict(timeout=0.15, prices=None, model="fake"))
            env = dict(os.environ, RNAV_HOME=str(path / "cache"))
            data, _ = bench["agent"](args, path, env, path, "timeout-test")
            self.assertEqual(data["error"], "timeout")

    @patch("subprocess.Popen", offline)
    def test_all_profiles(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            source = root / "tokio"
            file = source / "tokio/src/sync/rwlock.rs"
            file.parent.mkdir(parents=True)
            file.write_text("const MAX_READS: u32 = 10;\n")
            git = bench["git"]
            git(source, "init", "-q")
            git(source, "add", ".")
            git(source, "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                "commit", "--no-gpg-sign", "-qm", "fixture")
            dest = root / "out"
            cmd = ["rnav-bench", "run", "--task", "rust-limit", "--cache", str(root),
                   "--model", "fake", "--prices", "2", "1", "5", "--repeat", "2", "--out", str(dest)]
            for profile in ("baseline", "optimized", "rnav", "sdk"):
                cmd.extend(["--profile", profile])
            with patch.dict(bench["PINS"], tokio=git(source, "rev-parse", "HEAD")), \
                    patch.object(sys, "argv", cmd), patch("shutil.which", return_value="mock"):
                self.assertEqual(bench["main"](), 0)
            rows = [json.loads(line) for line in (dest / "results.jsonl").read_text().splitlines()]
            self.assertEqual(len(rows), 8)
            for row in rows:
                self.assertEqual(row["passed"], row["profile"] != "optimized")
                self.assertEqual(row["calls"], 1)
                self.assertEqual(row["rnav_calls"], int(row["profile"] in ("rnav", "sdk")))
                self.assertEqual(row["sdk_imports"], int(row["profile"] == "sdk"))
                self.assertAlmostEqual(row["usd"], 0.00023)
            self.assertIn("| optimized | 0/2 | 0/1 |", (dest / "report.md").read_text())
            self.assertEqual(git(source, "status", "--porcelain"), "")


if __name__ == "__main__":
    if sys.argv[1:2] == ["simulate"]:
        simulated_codex()
    else:
        unittest.main()
