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

    def test_automatic_short_names(self):
        import time

        def cli(*args):
            return subprocess.run([os.environ.get("RNAV_BIN", "rnav"), *args],
                                  cwd=self.root, check=True, capture_output=True).stdout

        self.other.write_text("RV(); RV(); rv(); RVtail(); πRV() # RV\n")
        cold = cli("RV", "--json")
        cache = self.root.parent / "cache"
        deadline = time.monotonic() + 10
        while not list(cache.rglob("extractor-version")):
            if time.monotonic() >= deadline:
                self.fail("short query did not warm the shared index")
            time.sleep(0.02)
        self.assertEqual(cli("RV", "--json"), cold)
        self.assertEqual(len(json.loads(cold)["references"]), 3)
        self.assertEqual(len(json.loads(cli("rv", "--json"))["references"]), 1)
        self.assertIn(b"[RV comment]", cli("inspect", "RV"))
        self.assertIn(b"RVtail()", cli("RV", "--rename", "Result"))
        self.assertIn(b"test_app.py", cli("files", "RVtail"))
        self.other.write_text("X()\n")
        self.assertIn(b"test_app.py", cli("X"))
        (self.root / "new.py").write_text("X()\n")
        self.other.unlink()
        self.assertIn(b"new.py", cli("X"))
        self.assertNotIn(b"test_app.py", cli("X"))
        self.assertEqual(len(list(cache.rglob("trigram.idx"))), 1)

    def test_query_related_edits(self):
        def cli(*args):
            with patch.dict(os.environ, RNAV_VERIFY_CMD="git diff --check"):
                return subprocess.run([os.environ.get("RNAV_BIN", "rnav"), *args],
                                      cwd=self.root, capture_output=True, text=True)

        api = self.root / "api.go"
        original = ("package p\n// Fetch outside\n\n// Fetch returns Fetch, unlike FetchAll.\n"
                    "func Fetch(x int) int { if x > 1 { return 10 }; return 10 }\n"
                    "func other() int { return 10 }\nfunc use() int { return Fetch(1) }\n")
        api.write_text(original)
        self.assertIn("--set-arg 0", cli("Fetch").stdout)
        params = ["Fetch", "--add-param", "base int", "--default", "10", "--replace-body"]
        for old in ("return 10", "func other", "missing"):
            self.assertNotEqual(cli(*params, old, "return base", "--apply").returncode, 0)
            self.assertEqual(api.read_text(), original)
        result = cli(*params, "{ return 10 }", "{ return base }", "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("verify: OK (git diff --check)", result.stdout)
        self.assertIn("Sample diff", result.stdout)
        self.assertIn("Fetch(1, 10)", api.read_text())
        self.assertIn("func other() int { return 10 }", api.read_text())
        rename = ["Fetch", "--rename", "Lookup", "--doc"]
        self.assertIn("// Lookup returns Lookup, unlike FetchAll.", cli(*rename).stdout)
        self.assertNotIn("Lookup", api.read_text())
        result = cli(*rename, "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("// Fetch outside", api.read_text())
        self.assertIn("// Lookup returns Lookup, unlike FetchAll.", api.read_text())
        self.assertIn("Lookup(1, 10)", api.read_text())

    def test_short_query(self):
        def cli(*args):
            with patch.dict(os.environ, RNAV_VERIFY_CMD="git diff --check"):
                return subprocess.run([os.environ.get("RNAV_BIN", "rnav"), *args],
                                      cwd=self.root, capture_output=True, text=True)

        (self.root / "go.mod").write_text("module example\n")
        (self.root / "api").mkdir()
        api = self.root / "api/client.go"
        api.write_text("package api\nfunc Fetch(x int) {}\n")
        caller = self.root / "caller.go"
        caller.write_text('package main\nimport c "example/api"\nfunc f() { c.Fetch(1) }\n')
        original = api.read_bytes(), caller.read_bytes()
        scope = ["Fetch", "--package", "api", "--include-callers"]
        self.assertIn("1 definitions, 1 calls", cli(*scope).stdout)
        self.assertIn("api/client.go", cli("query", "Fetch", "--defs").stdout)
        info = cli("Fetch", "--calls", "--import", "example/api", "--json")
        self.assertEqual(len(json.loads(info.stdout)["references"]), 1)
        self.assertIn("c.Fetch(1, 5)", cli("c.Fetch", "--insert-arg", "1", "5").stdout)
        add = scope + ["--add-param", "limit int", "--default", "5"]
        self.assertIn("c.Fetch(1, 5)", cli("Fetch", *add[-4:]).stdout)
        self.assertNotEqual(cli("Fetch", "--verify").returncode, 0)
        preview = cli(*add)
        self.assertIn("c.Fetch(1, 5)", preview.stdout, preview.stderr)
        for args in (add + ["--expect", "1"], scope + ["--drop-param", "bad"],
                     scope + ["--set-arg", "3", "5"], scope + ["--bogus"]):
            self.assertNotEqual(cli(*args, "--apply").returncode, 0)
            self.assertEqual(original, (api.read_bytes(), caller.read_bytes()))
        result = cli(*add, "--apply", "--verify", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["verification"]["code"], 0)
        self.assertIn("Fetch(x int, limit int)", api.read_text())
        self.assertIn("c.Fetch(1, 5)", caller.read_text())
        self.assertEqual(cli(*scope, "--drop-param", "limit", "--apply").returncode, 0)
        self.assertEqual(original, (api.read_bytes(), caller.read_bytes()))
        caller.write_text(caller.read_text().replace("Fetch(1)", "Fetch()"))
        self.assertNotEqual(cli(*add, "--apply").returncode, 0)
        self.assertEqual(api.read_bytes(), original[0])
        api.write_text("package api\nfunc Fetch(x int) {}\nfunc Fetch(y int) {}\n")
        self.assertNotEqual(cli(*scope, "--rename", "Lookup", "--apply").returncode, 0)
        self.assertNotIn("Lookup", api.read_text())

    def test_cli_transform(self):
        def cli(*args, edits=None):
            return subprocess.run([os.environ.get("RNAV_BIN", "rnav"), *args],
                                  cwd=self.root, input=json.dumps(edits),
                                  text=True, capture_output=True)

        api = self.root / "api.go"
        api.write_text("package p\nfunc Fetch(x int) {}\n")
        caller = self.root / "caller.go"
        caller.write_text("package p\nfunc f() { Fetch(1) } // Fetch\n")
        original = api.read_bytes(), caller.read_bytes()
        imported = self.root / "other.go"
        imported.write_text('package p\nimport lib "example/api"\nfunc g() { lib.Read(1) }\n')
        self.assertIn("[import example/api, explicit]", cli("inspect", "Read").stdout)
        scoped = cli("plan", "transform", edits=[
            dict(op="rename", name="Read", new="Load", filter=dict(import_path="example/api"))])
        self.assertIn("no declarations", scoped.stderr)
        self.assertIn("lib.Load(1)", scoped.stdout)
        narrow = cli("plan", "transform", edits=[
            dict(op="argument", name="Read", index=0, action="replace", new="2",
                 filter=dict(import_path="example/api", receiver="lib"))])
        self.assertIn("all aliases", narrow.stderr)
        self.assertIn("lib.Read(2)", narrow.stdout)
        info = cli("inspect", "Fetch", "missing")
        self.assertEqual(info.returncode, 0, info.stderr)
        for role in ("def", "call", "comment"):
            self.assertIn(f"[Fetch {role}]", info.stdout)
        edits = [
            dict(op="literal", path="api.go", old="x int", new="x, y int"),
            dict(op="argument", name="Fetch", action="insert", index=1, new="2", expect=1),
            dict(op="rename", name="Fetch", new="Lookup", expect=2),
        ]
        preview = cli("plan", "transform", edits=edits)
        self.assertIn("Lookup(1, 2)", preview.stdout, preview.stderr)
        for invalid in (dict(edits[1], expect=2), dict(edits[1], index=4),
                        dict(edits[2], typo=True), edits[0], dict(edits[0], old="missing")):
            result = cli("commit", "transform", edits=edits + [invalid])
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(original, (api.read_bytes(), caller.read_bytes()))
        with patch.dict(os.environ, RNAV_VERIFY_CMD="git diff --check"):
            result = cli("commit", "transform", "--verify", edits=edits)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Lookup(x, y int)", api.read_text())
        self.assertIn("Lookup(1, 2) } // Fetch", caller.read_text())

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
