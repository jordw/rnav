# Step 2d: 2b merged onto 2c, the walk cache per OS, `orient`/`focus` on Windows

Log of the step that joined the two halves of step 2: 2b (`rw/kind-owl`:
native `files` annotations, the `internal/loops` port, index-driven search)
was written against main from before 2c (portable paths and fs calls,
Windows/macOS CI, release packaging). This step merges it, decides where the
walk cache may run, and makes `orient`/`focus` native on Windows.
`handoff::NATIVE` is untouched (empty).

Commits: the merge (89605a4), the walk cache's file-system check (43fcdfc),
`orient`/`focus` on the shared path helpers (3b9d29d), and this log.

## 1. The merge

Conflicts and how each was resolved (both sides' behaviour kept):

| file | 2c (main) | 2b (kind-owl) | resolved |
|---|---|---|---|
| `files.rs` | gopath root, index key (Abs + EvalSymlinks, `%USERPROFILE%`), non-UTF-8 root, glob through `rpath.FromUser`, Go's OS-path sort | `home_key_dir`/`existing_rnav_dir` (glob path finds the index dir without creating it) via `canonicalize` + `$HOME` | 2c's key computation, factored as `home_abs`/`home_key_dir`; `existing_rnav_dir` built on them (so the glob path finds exactly the dir `home_rnav_dir` uses, on every OS); the glob path takes the walk cache's set, filtered by the FromUser'd pattern, sorted by `os_path_cmp` |
| `main.rs` | every module on every OS, release stamp, orient/focus arm (Unix) | `files` on a 1 GiB-stack thread, `__symdump`, loops/symbols/walkcache modules (Unix, as all of main was then) | all of it; modules unconditional; a test hook's path arg decoded once (`os_path`); an orient/focus hand-off passes the original argv (the bytes Rust parses are lossy on Windows) |
| `extract.rs` | `parse_symbols` (orient/focus) | `parsing()` (marks the thread for the panic hook) | both; `parse_symbols` uses `parsing()` |
| `handoff.rs` | orient/focus on Unix | `__symdump` | union (and, in 3b9d29d, one list for every OS) |
| `Cargo.toml`/lock | `memchr`, `memmap2` Unix-only | `libc` | `memchr`; `memmap2` and `libc` Unix-only |
| `scripts/rs-ci-diff` | `--native`, `$exe`, platform list, orient/focus steps | mutation list, symdump step | all; the mutation copy is untarred into the shell's spelling of the dir (2c's Git Bash fix); the symdump step runs on this repo in `--native` too, on the fixtures and loops literals on Linux |
| `scripts/rs-shared-index` | compiled counting wrapper (Windows) | no sidecar | wrapper, no sidecar |
| README | | | both, rewritten below |

Merged without conflict but needing a change to build everywhere:
`index::with_content_filter` mapped the index with `memmap2` directly (now
`fsx::map_read`: a read on Windows, where a mapping would block the
writer's rename); `symbols::analyze_loops` used `OsStrExt`; `walkcache.rs`
is split into a portable front and the Unix snapshot engine
(`walkcache/snap.rs`, libc's `fstatat`); `loops::lang` takes
`filepath.Base`'s separators (on Windows a root-level `Rakefile` was
missed by a `/`-only base).

## 2. The walk cache per OS

The snapshot (2b, `walkcache.rs`) proves "this directory's listing is what
I recorded" from an equal (dev, ino, mtime, ctime) taken before the readdir,
observed more than `SLACK` (3 s) after the times it shows. That holds only
if (1) every entry added, removed or renamed moves the directory's mtime and
ctime, at once and visibly to the next stat, and (2) those times come from
the clock `SLACK` is measured against. ctime is what makes it robust: a tool
that resets a directory's mtime after changing it (tar does) cannot reset
ctime. 2b assumed both everywhere. Now they are checked: the root's file
system on every query (one statfs, ~1 µs), and every other file system the
walk meets inside the repo the first time it records a directory on it
(once per st_dev). Untrusted anywhere: no snapshot, the query walks, as Go.

**Linux** (statfs `f_type`). Trusted: ext2/3/4, xfs, btrfs, tmpfs, f2fs,
zfs, overlayfs. Local file systems that update the parent's mtime and ctime
inside create/unlink/rename/link/mkdir/rmdir, nanosecond fields from the
kernel's coarse clock (one tick, or multigrain stamps on 6.x): inside
`SLACK`. overlayfs copies a directory up before it changes an entry in it,
and reports the upper directory's times from then on, so the change moves
them. Not trusted (walk): NFS (stats come from the client's attribute cache,
30–60 s for directories by default, while another client or the server
changes the listing; times are the server's clock), CIFS/SMB (server times,
client caching), every FUSE file system (sshfs, Docker Desktop's
virtiofs/gRPC-FUSE bind mounts, cloud buckets: times may be cached or made
up), 9p (WSL's `/mnt/c`), vfat/exfat (2 s times, no ctime of their own),
ntfs3, ecryptfs, and anything not examined.

**macOS** (statfs `f_fstypename`). Trusted: apfs, hfs (local, POSIX
directory times; HFS+ keeps whole seconds, inside `SLACK`). Not trusted:
smbfs, nfs, msdos, exfat, webdav, macFUSE and the rest.

**Windows: off.** The cache would need, first, a volume allow-list as on
Unix: NTFS moves a directory's LastWriteTime on entry changes, but FAT32 and
exFAT keep no directory times worth the name, and SMB shares answer from the
redirector's directory and file-info caches (DirectoryCacheLifetime and
FileInfoCacheLifetime, 10 s by default), so a stat can predate a listing
change. Second, ctime and dev/ino: ChangeTime (FILE_BASIC_INFO via
GetFileInformationByHandleEx), the volume serial and the file index exist,
but not in stable std (own FFI). Third, and decisive for whether it is worth
it: the design's floor is one lstat per eligible file per query (the 1 MiB
test and ContentFilter's mtime/size check need it). On Windows a Rust lstat
is a handle open per file (CreateFileW, GetFileInformationByHandle,
CloseHandle, plus filter drivers such as Defender), while the walk it would
replace gets every entry's size and times in bulk from the directory
listing. So the cache is not expected to beat the walk there without a
different design, and no Windows host was available to measure that or to
check NTFS's directory times under load. Unsure, so it walks.

**Other Unixes**: not examined; walk.

`libc` is kept, Unix-only: the cache's fast path stats each file through its
directory's fd (`openat`/`fstatat`, no path resolution per file; 2b measured
it as the floor of a warm query) and the file-system check needs `statfs`;
std has neither. The snapshot magic moved to `03`, so a snapshot written
without the check is discarded.

Checked here (Linux): a repo on fuse-overlayfs walks on every query (trace
`fs`, no snapshot file) and the mutation list is 81/81 identical on it; a
FUSE mount appearing inside an ext4 repo turns the cache off (trace
`unsafe`) and it comes back after the unmount (`new`). A unit test checks
`/proc`, `/sys` (Linux) and `/dev` (macOS) are untrusted. The macOS side
(apfs trusted) is exercised by the `native` CI job, whose mutation list runs
with `RNAV_RS_WALKCHECK=1` (each query's file set also checked against a
real walk).

Not done: a file system mounted deep inside a repo is found only while
walking, so each query there walks twice (the partial snapshot walk, then
the real one) until the mount goes. Rare; a "disabled" marker in the
snapshot would avoid it.

## 3. `orient`/`focus` on Windows

`readcmd.rs` had its own Unix-flavoured getwd, repoRoot, filepath.Rel,
cutAddr, rebaseArgFrom, normScope, InScope, path.Base, MatchGlob and
NormalizeRoot (2a's log: "they merge when both land"). There is now one set,
in `files.rs`, on `gopath.rs` (Go's path/filepath and rpath for the build
target), used by both commands. With it:

- `orient --glob` goes through `rpath.FromUser`, as `runOrient` does;
- `orient --in` normalizes each scope once per command (Go's `scopeCache`),
  not once per symbol;
- isTestish's `filepath.Base`, `filepath.Ext` (signature.rs) and
  `loops.lang` take Windows separators;
- symstore: `filepath.Join`/`IsAbs` from gopath, the symbol table read
  through `fsx::map_read`, error texts from `gopath::errno_text`;
- `gopath::errno_text` on Unix is strerror with the first letter lowered
  (Go's table for the errors a path or read meets), one function for every
  command: it fixes EPERM ("operation not permitted", where ErrorKind said
  "permission denied") and drops symstore's Linux-numbered table, which was
  wrong on macOS (36 and 40 are other errors there);
- `files`'s annotation cache joins the hit path as `filepath.Join` does
  (what a parser panic names under `RNAV_DEBUG`);
- no `cfg(unix)` left on readcmd/symstore/signature; `handoff::implemented`
  is one list for every OS.

Sharing found two latent `files.rs` differences from Go, both fixed and now
in `rust/rsdiff/platform.txt` (the pre-merge build fails them, 2 of 7 in an
ad hoc list): `--in /` matched every file (normScope's `/` was trimmed to
"", which means the whole repo), and an absolute scope that is a symlink was
lstat'd in its repo-relative form instead of as typed.

Harnesses: `rs-ci-diff` runs the orient/focus lists on every OS (the
`OS=Windows_NT` skip is gone); `gen_readcmd.py` writes UTF-8 with LF
(Windows' text mode would add a CR that rsdiff passes on as argv);
`mkcorpus-readcmd.sh` writes its Python-made files the same way; the file
named with a colon is best-effort (Windows has none).

## Verification (Linux arm64, 2026-12-06)

- Gates: `go test ./...`, gofmt, `cargo fmt --check`, `cargo clippy
  --workspace --all-targets -D warnings`, `cargo test --workspace`, and
  `cargo clippy -p rnav --all-targets -D warnings` for
  x86_64-pc-windows-msvc and aarch64-apple-darwin: clean.
- `scripts/rs-ci-diff` (full), after the merge and on the final tree: all passed. Final run:
  rsdiff this repo 103/103 and 102/102; synthetic + platform 178/178 (6
  case-variant lines skipped on Linux); orient/focus 1,136/1,136 on this
  repo and 452/452 on the readcmd corpus; mutations 81/81 and 80/80
  (WALKCHECK); rsdiff-index identical (full and trigram half);
  rs-writer-ticks identical; parsers 0 differing; symdump 0 differing on
  this repo (906 files), the loops literals (5,134) and the fixtures
  (22,715); editcore; rs-shared-index 0 failures. `--native` passes too.
- kubernetes (shallow clone, 32k files), merged build: `common.txt` +
  `kubernetes.txt` + `mutations.txt` with WALKCHECK 181/181; `readcmd.txt` +
  `readcmd-kubernetes.txt` + `gen_readcmd.py` 100 files seed 21: 3,766/3,766.
- Not run here: macOS and Windows. This VM runs neither; their `native`
  CI jobs are the check (orient/focus lists, the mutation list and symdump
  now run there for the first time).

## Benchmarks (kubernetes, after the merge)

`python3 rust/bench_files.py <k8s> 5 go=<rnav-go> rs2b=<rw/kind-owl tip>
rsmerged=<this build> --modes warm,warm+tick,warm+edit`, wall ms, median of
5 interleaved rounds; same host as 2b (2 vCPU arm64, ±20–40 % noise).

| query | mode | Go | 2b | merged | Go/merged |
|---|---|---:|---:|---:|---:|
| `files NewForConfigOrDie` | warm | 447 | 63 | 60 | 7.4× |
| | warm+tick | 591 | 170 | 174 | 3.4× |
| | warm+edit | 602 | 176 | 171 | 3.5× |
| `files TODO` | warm | 551 | 127 | 143 | 3.9× |
| | warm+tick | 665 | 264 | 255 | 2.6× |
| `files --regex 'func \(kl \*Kubelet\) [a-z]'` | warm | 818 | 173 | 166 | 4.9× |
| | warm+tick | 1,037 | 289 | 294 | 3.5× |
| `files '**/*_test.go'` | warm | 438 | 31 | 31 | 14.3× |
| | warm+tick | 437 | 34 | 33 | 13.4× |
| `files NewForConfigOrDie --in pkg/kubelet` | warm | 502 | 60 | 59 | 8.6× |
| | warm+tick | 665 | 191 | 177 | 3.8× |
| `files 'func (kl *Kubelet)'` | warm | 419 | 45 | 44 | 9.6× |
| | warm+tick | 542 | 163 | 154 | 3.5× |

The speedup survived: merged and 2b are within noise of each other (and of
2b's own table), the per-query statfs included. Peak RSS: Go 12–42 MB, Rust
12–40 MB.

## Left

- macOS and Windows results from CI (above).
- Windows: `files` walks on every query (no walk cache); see section 2 for
  what a Windows design would need.
- The deep-mount double walk (section 2).
- `NATIVE` stays empty: the flip is the parent's.
