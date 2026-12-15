"""Typed Python interface to the rnav executable. Offsets are UTF-8 bytes."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from dataclasses import dataclass, field
from typing import Callable, Iterable, Iterator

__all__ = [
    "Repo", "File", "Symbol", "Reference", "Selection", "Transaction", "Plan",
    "VerificationResult", "RnavError", "StaleSelectionError", "VerificationError",
]


class RnavError(Exception):
    """The request failed. See the message for recovery details."""


class StaleSelectionError(RnavError):
    """The selected bytes changed. Fetch fresh references before retrying."""


@dataclass(frozen=True)
class VerificationResult:
    code: int
    output: str

    @property
    def ok(self) -> bool:
        return self.code == 0


@dataclass(frozen=True)
class Plan:
    paths: tuple[str, ...]
    count: int
    diff: str
    applied: bool
    verification: VerificationResult | None = None


class VerificationError(RnavError):
    """The edit landed, but verification failed or no check was available."""

    def __init__(self, result: Plan):
        self.result = result
        super().__init__(result.verification.output if result.verification else "Verification failed")


def _digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()[:16]


def _file(root: Path, path: str) -> Path:
    if not path or "\\" in path or ":" in path or "\0" in path:
        raise RnavError(f"Invalid path: {path!r}")
    current = root
    for part in path.split("/"):
        if part.lower() in ("", ".", "..", ".git"):
            raise RnavError(f"Invalid path: {path!r}")
        current = current / part
        if current.is_symlink():
            raise RnavError(f"Symlink not allowed: {current}")
    return current


@dataclass(frozen=True)
class File:
    root: Path = field(repr=False)
    path: str
    hash: str

    def read_bytes(self) -> bytes:
        try:
            data = _file(self.root, self.path).read_bytes()
        except OSError as exc:
            raise StaleSelectionError(self.path) from exc
        if _digest(data) != self.hash:
            raise StaleSelectionError(self.path)
        return data

    def contains(self, text: str) -> bool:
        return text.encode() in self.read_bytes()


@dataclass(frozen=True)
class _Location(File):
    name: str
    language: str
    line: int
    start: int
    end: int

    @property
    def address(self) -> str:
        return f"{self.path}:{self.line}"


@dataclass(frozen=True)
class Symbol(_Location):
    kind: str
    end_line: int

    @property
    def line_count(self) -> int:
        return self.end_line - self.line + 1

    @property
    def text(self) -> str:
        return self.read_bytes()[self.start:self.end].decode()


@dataclass(frozen=True)
class Reference(_Location):
    col: int
    role: str
    classification: str
    is_test: bool
    text: str
    kind: str | None = None
    receiver: str | None = None
    scope: str | None = None
    alias: str | None = None
    import_path: str | None = None
    confidence: str | None = None
    arguments: tuple[tuple[int, int], ...] | None = None

    def __post_init__(self):
        if self.arguments is not None:
            object.__setattr__(self, "arguments", tuple(tuple(span) for span in self.arguments))

    @property
    def is_code(self) -> bool:
        return self.classification == "code"

    @property
    def is_call(self) -> bool:
        return self.role == "call"


class Selection(tuple[Reference, ...]):
    """Immutable, ordered reference snapshots."""

    def where(self, predicate: Callable[[Reference], bool]) -> Selection:
        return Selection(filter(predicate, self))


class Repo:
    def __init__(self, path: str | Path = ".", *, binary: str | Path | None = None):
        start = Path(path).resolve(strict=True)
        self.root = next((p for p in (start, *start.parents) if (p / ".git").exists()), None)
        if self.root is None:
            raise RnavError(f"No Git repository at {start}")
        exe = shutil.which(str(binary or os.getenv("RNAV_BIN") or "rnav"))
        if not exe:
            raise RnavError("Install the rnav executable or set RNAV_BIN")
        self.binary = str(Path(exe).resolve())

    def _batch(self, action: str, **fields) -> dict:
        body = json.dumps({"schema": 1, "request": dict(action=action, **fields)}).encode()
        proc = subprocess.run([self.binary, "batch", "--json"], cwd=self.root, input=body, capture_output=True)
        try:
            response = json.loads(proc.stdout)
        except ValueError as exc:
            diagnostic = proc.stderr.decode(errors="replace")[:500]
            raise RnavError(f"Expected JSON from {self.binary}. Check the rnav version. {diagnostic}") from exc
        if not isinstance(response, dict) or response.get("schema") != 1:
            raise RnavError("Unsupported rnav JSON schema")
        if "error" in response:
            error = response["error"]
            cls = StaleSelectionError if error["kind"] == "stale" else RnavError
            raise cls(error["message"])
        result = response["result"]
        if proc.returncode and not result.get("verification"):
            raise RnavError(f"Unexpected rnav exit {proc.returncode}")
        return result

    def refs(self, name: str, *, include_noncode: bool = False, receiver: str | None = None,
             package: str | None = None, import_path: str | None = None, aliases: bool = False) -> Selection:
        options = {}
        if receiver is not None or package is not None or import_path is not None or aliases:
            options["filter"] = dict(receiver=receiver, package=package, import_path=import_path, aliases=aliases)
        try:
            result = self._batch("refs", name=name, include_noncode=include_noncode, syntax=True, **options)
        except RnavError as exc:
            message = str(exc).lower()
            if options or "unknown field `syntax`" not in message:
                raise
            result = self._batch("refs", name=name, include_noncode=include_noncode)
        return Selection(Reference(self.root, **r) for r in result["references"])

    def symbols(self, *, kind: str | None = None, name: str | None = None,
                path: str | None = None, package: str | None = None) -> tuple[Symbol, ...]:
        options = {} if package is None else {"package": package}
        result = self._batch("symbols", kind=kind, name=name, path=path, **options)
        return tuple(Symbol(self.root, **s) for s in result["symbols"])

    def file(self, path: str) -> File:
        source = _file(self.root, path)
        if not source.is_file():
            raise RnavError(f"Expected a regular file: {path}")
        return File(self.root, path, _digest(source.read_bytes()))

    def files(self, pattern: str = "**") -> Iterator[File]:
        for path in self._batch("files", pattern=pattern)["files"]:
            yield self.file(path)

    def transaction(self) -> Transaction:
        return Transaction(self)

    def rename(self, refs: Iterable[Reference], new: str, *, verify: bool = False) -> Plan:
        with self.transaction() as tx:
            tx.rename(refs, new)
            return tx.commit(verify=verify)


class Transaction:
    """Queue edits against original bytes. Exiting the context never commits."""

    def __init__(self, repo: Repo):
        self.repo = repo
        self._targets: dict[str, dict] = {}
        self._closed = False

    def __enter__(self) -> Transaction:
        self._check()
        return self

    def __exit__(self, *exc):
        self._closed = True

    def _check(self):
        if self._closed:
            raise RnavError("Transaction is closed")

    def _add(self, target: File, **change):
        self._check()
        if target.root != self.repo.root:
            raise RnavError("Selection belongs to another repository")
        entry = self._targets.setdefault(target.path, dict(op="edit", path=target.path,
                                                          hash=target.hash, changes=[]))
        if entry.get("hash") != target.hash:
            raise StaleSelectionError(f"Conflicting snapshots for {target.path}")
        entry["changes"].append(change)

    def replace(self, target: Reference | File | str, old: str, new: str | None = None,
                *, all: bool = False) -> None:
        """replace(ref, replacement) or replace(file, old, new, all=False)."""
        if isinstance(target, Reference):
            if new is not None or all:
                raise TypeError("Use replace(reference, replacement)")
            self._add(target, op="span", start=target.start, end=target.end, old=target.name, new=old)
        else:
            if new is None or isinstance(target, Symbol):
                raise TypeError("Use replace(file, old, new)")
            file = self.repo.file(target) if isinstance(target, str) else target
            self._add(file, op="literal", old=old, new=new, all=all)

    def rename(self, refs: Iterable[Reference], new: str) -> None:
        selected = tuple(refs)
        if not selected or len({ref.name for ref in selected}) != 1 or not new:
            raise RnavError("Rename requires references to one name and a nonempty replacement")
        for ref in selected:
            self.replace(ref, new)

    def _argument(self, ref: Reference, index: int, action: str, new: str) -> None:
        if not ref.is_call or ref.arguments is None:
            raise RnavError("Expected a call with parsed arguments")
        if not 0 <= index < len(ref.arguments) + (action == "insert"):
            raise RnavError("Argument index out of range")
        self._add(ref, op="argument", start=ref.start, name=ref.name, index=index, action=action, new=new)

    def replace_argument(self, ref: Reference, index: int, value: str) -> None:
        self._argument(ref, index, "replace", value)

    def insert_argument(self, ref: Reference, index: int, value: str) -> None:
        self._argument(ref, index, "insert", value)

    def drop_argument(self, ref: Reference, index: int) -> None:
        self._argument(ref, index, "drop", "")

    def create(self, path: str, content: str) -> None:
        self._check()
        _file(self.repo.root, path)
        if path in self._targets:
            raise RnavError(f"Duplicate target: {path}")
        self._targets[path] = dict(op="create", path=path, content=content)

    def drop(self, target: Symbol | str) -> None:
        if isinstance(target, str):
            path, sep, name = target.rpartition(":")
            if not sep or not name:
                raise RnavError("Expected path:Symbol")
            matches = self.repo.symbols(path=path, name=name)
            if len(matches) != 1:
                raise RnavError(f"{target} matched {len(matches)} symbols")
            target = matches[0]
        self._add(target, op="drop", start=target.start, end=target.end, name=target.name)

    def _send(self, action: str, **kwargs) -> Plan:
        self._check()
        result = self.repo._batch(action, files=list(self._targets.values()), **kwargs)
        check = result["verification"]
        return Plan(tuple(result["paths"]), result["count"], result["diff"], result["applied"],
                    VerificationResult(**check) if check else None)

    def plan(self) -> Plan:
        return self._send("plan")

    def diff(self) -> str:
        return self.plan().diff

    def commit(self, *, verify: bool = False) -> Plan:
        result = self._send("commit", verify=verify)
        self._closed = True
        if result.verification and not result.verification.ok:
            raise VerificationError(result)
        return result
