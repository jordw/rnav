"""Integration tests against the actual Rust binary and temporary Git roots."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from rnav import Repo, RnavError, StaleSelectionError, VerificationError


class SdkTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve() / "repo"
        self.root.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        env = patch.dict(os.environ, RNAV_HOME=str(self.root.parent / "cache"), RNAV_VERIFY_CMD="")
        env.start()
        self.addCleanup(env.stop)
        self.repo = Repo(self.root)
        self.src = self.root / "app.py"
        self.src.write_bytes("def old():\r\n    return 1\r\n\r\ns = 'π'; old()  # old\r\n".encode())
        self.other = self.root / "test_app.py"
        self.other.write_bytes(b"old()\n")

    def test_richer_references(self):
        source = (
            "from mod import target as alias\n"
            "def run():\n"
            "    value = pkg.target(first, nested(second))\n"
            "    other = value\n"
        ).encode()
        self.src.write_bytes(source)

        call, = self.repo.refs("target").where(lambda ref: ref.kind == "call")
        self.assertEqual(call.receiver, "pkg")
        self.assertEqual(call.scope, "run")
        args_start = source.index(b"first, nested")
        nested_end = source.index(b"))", args_start) + 1
        self.assertEqual(call.arguments, ((args_start, args_start + 5),
                                          (args_start + 7, nested_end)))
        self.assertIsInstance(call.arguments, tuple)
        self.assertTrue(all(isinstance(span, tuple) for span in call.arguments))

        imported, = self.repo.refs("target").where(lambda ref: ref.kind == "import")
        self.assertEqual(imported.alias, "alias")
        self.assertIsNone(imported.arguments)

        assignment, = self.repo.refs("value").where(lambda ref: ref.line == 3)
        self.assertEqual(assignment.kind, "assignment")
        self.assertEqual(assignment.scope, "run")

    def test_refs_fallback_for_old_binary(self):
        original = self.repo._batch
        calls = []

        def old_binary(action, **fields):
            calls.append(fields.copy())
            if fields.get("syntax"):
                raise RnavError("unknown field `syntax`, expected `name` or `include_noncode`")
            return original(action, **fields)

        with patch.object(self.repo, "_batch", side_effect=old_binary):
            refs = self.repo.refs("old")
        self.assertEqual(len(refs), 3)
        self.assertEqual(calls, [
            {"name": "old", "include_noncode": False, "syntax": True},
            {"name": "old", "include_noncode": False},
        ])
        self.assertTrue(all(ref.kind is None for ref in refs))

    def test_refs_propagates_other_errors(self):
        with patch.object(self.repo, "_batch", side_effect=RnavError("unexpected syntax error")) as batch:
            with self.assertRaisesRegex(RnavError, "unexpected syntax error"):
                self.repo.refs("old")
            batch.assert_called_once()

    def test_go_selectors_and_argument_edits(self):
        app = self.root / "app"
        app.mkdir()
        go = app / "app.go"
        src = (
            'package app\nimport (\n api "demo/client"\n "demo/other"\n)\n'
            'func Run() { api.Fetch("π", nested(1,2)); other.Fetch(2); obj.api.Fetch(7) }\n'
            'func local(api Handler) { api.Fetch(2) }\n'
            'func shadowed() { api := Client{}; api.Fetch(3) }\n'
            'func next() { api.Fetch("π", nested(1,2)) }\n'
        )
        go.write_text(src)
        (app / "external_test.go").write_text('package app_test\nfunc Run(){ api.Fetch() }\n')
        (app / "child").mkdir()
        (app / "child" / "child.go").write_text('package child\nimport api "demo/client"\nfunc Run(){ api.Fetch() }\n')
        self.assertEqual(len(self.repo.symbols(name="Run", package="app")), 1)
        orient = subprocess.check_output([self.repo.binary, "orient", "Run", "--package", "."],
                                         cwd=app, text=True)
        self.assertIn("app/app.go", orient)
        self.assertNotIn("external_test.go", orient)
        self.assertNotIn("child.go", orient)
        self.assertEqual(len(self.repo.refs("Fetch", receiver="api", package="app")), 5)
        refs = self.repo.refs("Fetch", package="app", import_path="demo/client")
        self.assertEqual([r.line for r in refs], [6, 9])
        self.assertTrue(all(r.confidence == "explicit" and r.receiver == "api" for r in refs))
        other, = self.repo.refs("Fetch", aliases=True, receiver="other")
        self.assertEqual((other.import_path, other.confidence), ("demo/other", "inferred"))
        tx = self.repo.transaction()
        for ref in refs:
            tx.replace_argument(ref, 1, "newValue(4,5)")
        self.assertIn("newValue", tx.diff())
        self.assertEqual(go.read_text(), src)
        tx.commit()
        self.assertEqual(go.read_text(), src.replace("nested(1,2)", "newValue(4,5)"))
        with self.assertRaises(StaleSelectionError):
            tx = self.repo.transaction()
            tx.drop_argument(refs[0], 0)
            tx.commit()

    def test_argument_edges(self):
        self.src.write_bytes(b"f()\r\nf(\r\n    a,\r\n    b,\r\n)\r\n")
        first, second = self.repo.refs("f")
        tx = self.repo.transaction()
        tx.insert_argument(first, 0, "x")
        tx.insert_argument(second, 1, "nested(1, 2)")
        tx.commit()
        self.assertEqual(self.src.read_bytes(), b"f(x)\r\nf(\r\n    a,\r\n    nested(1, 2),\r\n    b,\r\n)\r\n")
        first, second = self.repo.refs("f")
        tx = self.repo.transaction()
        tx.drop_argument(first, 0)
        tx.drop_argument(second, 1)
        tx.commit()
        self.assertEqual(self.src.read_bytes(), b"f()\r\nf(\r\n    a,\r\n    b,\r\n)\r\n")

    def test_argument_cli(self):
        self.src.write_text("client.fetch(1, 2)\nother.fetch(1, 2)\n")
        self.other.write_text("client.fetch(1)\n")
        def run(verb, *args):
            return subprocess.run([self.repo.binary, verb, "argument", "fetch", "--receiver", "client",
                                   "--index", "1", *args], cwd=self.root, capture_output=True, text=True)
        self.assertNotEqual(run("commit", "--replace", "4").returncode, 0)
        self.assertEqual(self.src.read_text(), "client.fetch(1, 2)\nother.fetch(1, 2)\n")
        self.other.write_text("client.fetch(1, 2)\n")
        preview = run("plan", "--replace", "4")
        self.assertEqual(preview.returncode, 0, preview.stderr)
        self.assertIn("+client.fetch(1, 4)", preview.stdout)
        self.assertIn("1, 2", self.other.read_text())
        applied = run("commit", "--replace", "4")
        self.assertEqual(applied.returncode, 0, applied.stderr)
        self.assertEqual(self.other.read_text(), "client.fetch(1, 4)\n")
        self.assertEqual(self.src.read_text(), "client.fetch(1, 4)\nother.fetch(1, 2)\n")
        self.assertEqual(run("commit", "--drop").returncode, 0)
        self.assertEqual(run("commit", "--insert", "5").returncode, 0)
        self.assertEqual(self.other.read_text(), "client.fetch(1, 5)\n")

    def test_selection(self):
        refs = self.repo.refs("old")
        self.assertEqual(len(refs), 3)
        self.assertTrue(all(r.is_code and r.language == "python" for r in refs))
        self.assertEqual(len(self.repo.refs("old", include_noncode=True)), 4)
        selected = refs.where(lambda r: r.is_call and not r.is_test)
        self.assertEqual(len(selected), 1)
        call = selected[0]
        self.assertEqual(call.address, "app.py:4")
        self.assertEqual(call.start, self.src.read_bytes().index(b"old()  #"))
        before = self.src.read_bytes()
        result = self.repo.rename(selected, "renamed")
        self.assertEqual(result.count, 1)
        self.assertEqual(self.src.read_bytes(), before.replace(b"old()  #", b"renamed()  #"))
        self.assertEqual(self.other.read_bytes(), b"old()\n")

    def test_mixed(self):
        files = list(self.repo.files("**/*.py"))
        self.assertEqual([f.path for f in files], ["app.py", "test_app.py"])
        self.assertTrue(files[0].contains("π"))
        sym, = self.repo.symbols(kind="function", name="old")
        self.assertEqual(sym.line_count, 2)
        self.assertIn("return 1", sym.text)
        os.environ["RNAV_VERIFY_CMD"] = "git diff --check"
        with self.repo.transaction() as tx:
            tx.replace(files[0], "return 1", "return 2")
            tx.replace(self.repo.refs("old").where(lambda r: r.is_test)[0], "updated")
            tx.create("nested/new.py", "updated()\n")
            preview = tx.plan()
            self.assertEqual(preview.count, 3)
            self.assertIn("+updated()", preview.diff)
            self.assertFalse((self.root / "nested").exists())
            self.assertIn("return 1", sym.text)
            result = tx.commit(verify=True)
            self.assertEqual(result.paths, preview.paths)
            self.assertTrue(result.verification.ok)
            self.assertTrue(result.applied)
        self.assertIn(b"return 2\r\n", self.src.read_bytes())
        self.assertEqual(self.other.read_bytes(), b"updated()\n")
        self.assertEqual((self.root / "nested/new.py").read_bytes(), b"updated()\n")
        with self.assertRaises(RnavError):
            tx.commit()
        with self.assertRaises(StaleSelectionError):
            files[0].contains("π")

    def test_stale_after_preview(self):
        self.src.write_bytes(b"a = old()\nb = old()\n")
        ref = self.repo.refs("old")[0]
        tx = self.repo.transaction()
        tx.create("missing.py", "")
        tx.replace(self.other.name, "old", "new")
        tx.replace(ref, "new")
        self.assertIn("+a = new()", tx.diff())
        self.src.write_bytes(b"b = old()\na = old()\n")
        with self.assertRaises(StaleSelectionError):
            tx.commit()
        self.assertEqual(self.other.read_bytes(), b"old()\n")
        self.assertFalse((self.root / "missing.py").exists())

    def test_overlap_and_ambiguous_literal(self):
        ref = self.repo.refs("old")[0]
        with self.assertRaises(RnavError):
            self.repo.rename([ref, ref], "new")
        tx = self.repo.transaction()
        tx.replace("app.py", "old", "new")
        with self.assertRaisesRegex(RnavError, "3 sites"):
            tx.plan()
        self.assertEqual(self.src.read_bytes().count(b"old"), 3)
        tx = self.repo.transaction()
        tx.replace("app.py", "old", "new", all=True)
        self.assertEqual(tx.commit().count, 3)

    def test_drop_and_no_autocommit(self):
        with self.repo.transaction() as tx:
            tx.drop("app.py:old")
        self.assertIn("def old", self.src.read_text())
        with self.repo.transaction() as tx:
            tx.drop("app.py:old")
            tx.commit()
        self.assertTrue(self.src.read_text().startswith("s = "))

    def test_conflict_and_paths(self):
        tx = self.repo.transaction()
        tx.replace("app.py", "return 1", "return 3")
        tx.create("test_app.py", "lost")
        with self.assertRaises(RnavError):
            tx.commit()
        self.assertIn("return 1", self.src.read_text())
        for path in ["../escape", ".git/config", "/absolute"]:
            with self.assertRaises(RnavError):
                self.repo.transaction().create(path, "bad")
        if os.name == "posix":
            (self.root / "out").symlink_to(self.root.parent)
            with self.assertRaises(RnavError):
                self.repo.transaction().create("out/escape", "bad")

    def test_failed_verification_is_applied(self):
        os.environ["RNAV_VERIFY_CMD"] = "exit 1"
        tx = self.repo.transaction()
        tx.create("new", "content")
        with self.assertRaises(VerificationError) as exc:
            tx.commit(verify=True)
        self.assertTrue(exc.exception.result.applied)
        self.assertEqual(exc.exception.result.verification.code, 1)
        self.assertEqual((self.root / "new").read_text(), "content")

    def test_cross_file_rename_and_verification(self):
        # Longer replacements must preserve the original offsets on the same line.
        self.src.write_bytes(b"old(); old()\n")
        if os.name == "posix":
            os.environ["RNAV_VERIFY_CMD"] = 'echo "$RNAV_CHANGED_FILES" >> checks'
        result = self.repo.rename(self.repo.refs("old"), "longer", verify=os.name == "posix")
        self.assertEqual(result.count, 3)
        self.assertEqual(self.src.read_bytes(), b"longer(); longer()\n")
        self.assertEqual(self.other.read_bytes(), b"longer()\n")
        if os.name == "posix":
            self.assertEqual((self.root / "checks").read_text().splitlines(), ["app.py test_app.py"])

    def test_foreign_selection_and_glob(self):
        sub = self.root / "lib"
        sub.mkdir()
        (sub / "more.py").write_bytes(b"old()\n")
        self.assertEqual([f.path for f in self.repo.files("lib/*.py")], ["lib/more.py"])
        subprocess.run(["git", "init", "-q"], cwd=sub, check=True)
        with self.assertRaises(RnavError):
            self.repo.rename(Repo(sub).refs("old"), "new")

    def test_protocol_rejects_bad_input(self):
        for target in [dict(op="create", path="../escape", content=""),
                       dict(op="create", path="test", content="", unknown=True),
                       dict(op="edit", path="app.py", changes=[])]:
            data = dict(schema=1, request=dict(action="commit", files=[target]))
            proc = subprocess.run([self.repo.binary, "batch", "--json"], cwd=self.root,
                                  input=json.dumps(data).encode(), capture_output=True)
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("error", json.loads(proc.stdout))
        self.assertFalse((self.root.parent / "escape").exists())
        self.assertFalse((self.root / "test").exists())


if __name__ == "__main__":
    unittest.main()
