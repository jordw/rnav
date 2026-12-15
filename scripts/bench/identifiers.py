"""Compare two rnav builds against the same working tree with isolated indexes."""
import argparse
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("terms", nargs="+")
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=Path("target/release/rnav"))
    parser.add_argument("--repeat", type=int, default=5)
    args = parser.parse_args()
    if args.repeat < 1:
        parser.error("--repeat must be positive")
    binaries = {"baseline": args.baseline.resolve(), "candidate": args.bin.resolve()}
    with tempfile.TemporaryDirectory() as tmp:
        def run(mode, *cmd):
            env = dict(os.environ, RNAV_HOME=str(Path(tmp) / mode), RNAV_HOOKS="1")
            start = time.perf_counter()
            result = subprocess.run([binaries[mode], *cmd], cwd=args.repo, env=env, capture_output=True)
            elapsed = (time.perf_counter() - start) * 1000
            if result.returncode and not (result.returncode == 1 and cmd[-1] == "--json"):
                raise RuntimeError(result.stderr.decode(errors="replace"))
            return elapsed, (result.returncode, result.stdout)

        for mode in binaries:
            cmd = ["__refresh-index"]
            if mode == "candidate":
                cmd.append("--short-names")
            ms, _ = run(mode, *cmd)
            index, = (Path(tmp) / mode).rglob("trigram.idx")
            print(mode, "build ms", round(ms, 1), "index bytes", index.stat().st_size, flush=True)
        for term in args.terms:
            samples = {mode: [] for mode in binaries}
            for i in range(args.repeat + 1):
                outputs = []
                for mode in list(samples)[::1 if i % 2 else -1]:
                    ms, data = run(mode, "query", term, "--json")
                    outputs.append(data)
                    if i:
                        samples[mode].append(ms)
                if outputs[0] != outputs[1]:
                    raise RuntimeError(f"result mismatch for {term}")
            print(term, "median ms", {k: round(statistics.median(v), 2)
                                     for k, v in samples.items()}, flush=True)


if __name__ == "__main__":
    main()
