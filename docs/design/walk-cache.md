# The walk cache: index-driven search

Code: `crates/rnav/src/walkcache.rs` (its module doc is the full argument,
including "Which file systems"), `walkcache/snap.rs` (the snapshot file),
`walk.rs`, `gitignore.rs`.

`files`, `refs` and the voted edits search a file set: "every file the walk
admits now". Walking a large repo on every query costs hundreds of
milliseconds, so rnav answers the same question from a snapshot of the last
walk, checked per query. This page says what the walk guarantees, why the
snapshot gives the same answer, and where it is not trusted.

## What the per-query walk guarantees

Without the cache, a query does: bring the index up to date
([index.md](index.md): a tick, when the 3 s walk TTL or `.git/index` says
so), walk the whole tree, then for each walked file apply the content
filter (literal search only) and read it. So:

1. **The file set is the file system at query time.** Whatever the tick did
   or missed (the TTL window, deferred patches in the dirty tracker), the
   walk lists every file the walker admits *now*: not ignored by name, by
   `.gitignore` (root and nested, last match wins) or by the default list;
   not a symlink; not inside a nested repo (a directory with `.git`); lstat
   size at most 1 MiB.
2. **The index only prunes, and never hides a hit.** The content filter
   reads a walked file when it is a trigram candidate, *or* not in the
   index's file table, *or* its stat (mtime ns, size) differs from the
   table's (or cannot be taken). So any file modified since it was indexed
   is read. The one change it cannot see is a content change that keeps
   both mtime and size (`touch -r`, or two writes within one timestamp tick
   around the index's read): literal search misses it, regex search (which
   reads every admitted file) does not. `harness/mutations.txt` pins both.
3. **Nothing else is cached.** No result depends on the walk stamp, the TTL
   or the dirty tracker, only on the file system and the index's bytes.

The tick's own directory-mtime check cannot replace the walk: it is a
heuristic with a 2 s slack that only decides what to re-index.

## What the snapshot records, and why that suffices

`rs-walk.snap` in the index dir:

- **Directories**: every directory the walk entered, with (dev, ino, ctime,
  mtime) from an lstat taken *before* its readdir, and its eligible files.
  Adding, removing or renaming an entry moves the directory's mtime and
  ctime; a chmod moves its ctime; replacing it moves its inode. So an equal
  stat proves an equal listing, as git's untracked cache assumes. ctime is
  what makes this robust: a tool that puts a directory's mtime back (tar
  does) cannot put back its ctime.
- **The racy window**: a change in the same timestamp tick as the
  observation would leave the stat equal. A record is "safe" only if both
  times are more than `SLACK` (3 s) older than the observation; otherwise
  the directory is re-listed on every query until it is observed safely.
- **Nested repos**: a directory with `.git` is recorded with its own stat;
  creating or removing `.git` moves it. A `.git` that is a symlink (it can
  start or stop resolving without its directory changing) disables the
  snapshot.
- **`.gitignore`**: each one is recorded with its stat, taken before the
  matcher reads it. Any change, or one appearing or disappearing (the
  root's switches the default-ignore mode), sends the query to a full walk,
  because the rules of the whole tree may have changed. A symlinked
  `.gitignore` disables the snapshot.
- **Files**: every eligible file is lstat'd per query, through its
  directory's fd (`openat`/`fstatat`, one open per directory, no path
  resolution per file; this is the floor of a warm query). That one stat is
  both the walker's 1 MiB test, which can flip in place, and the content
  filter's mtime/size test, so the per-file semantics are the walk's
  exactly.
- **Names** are recorded as raw bytes (`bstr`), valid UTF-8 or not.

A query re-lists only directories whose stat moved (or are racy), walks new
subdirectories, drops vanished subtrees, and rewrites the snapshot by
atomic rename (no fsync; a checksum rejects a torn file). Every record
carries what it was observed with, so concurrent writers are harmless:
whichever rename lands, each record in it is a true statement about the
moment it was observed. The snapshot is keyed by repo root and effective
uid (another user may not list the same directories). A glob query never
builds an index, so it uses the cache only when the index dir already
exists.

The search on top: literal patterns apply the content filter to the cached
lstats (candidates and the file table from one map of the index, keyed by
path bytes; a duplicated path takes the last entry's stat and is a
candidate if any entry is); regex searches read every admitted file (item 2
above); `--in` scopes and globs filter paths before any stat; reads run on
4+ threads; results are sorted as the walk would give them.

## Which file systems

The argument needs two properties: (1) every entry added, removed or
renamed moves the directory's mtime and ctime, at once and visibly to the
next stat; (2) those times come from a clock not more than `SLACK` off the
one rnav measures against. Where either is unknown, the cache is off and
every query walks.

- **Linux** (statfs `f_type`): trusted on ext2/3/4, xfs, btrfs, tmpfs, f2fs,
  zfs, overlayfs. Not trusted: NFS (attribute caching, server clock),
  CIFS/SMB, every FUSE file system, 9p (WSL's `/mnt/c`), vfat/exfat, ntfs3,
  ecryptfs, anything not examined.
- **macOS** (statfs `f_fstypename`): trusted on apfs and hfs.
- **Windows: off.** A design for it would need a volume allow-list (FAT and
  SMB redirector caches break property 1 or 2), FFI for ChangeTime and file
  ids, and above all a cheaper per-file stat: the cache's floor is one lstat
  per eligible file per query, which on Windows is a handle open per file,
  while the walk it replaces gets sizes and times in bulk from the
  directory listing. So `files` is not faster there than a walk.
- **Other Unixes**: not examined; walk.

The root's file system is checked on every query (one statfs, ~1 µs); a
file system mounted inside the repo is checked the first time the walk
records a directory on it (once per `st_dev`), and an untrusted one turns
the snapshot off until it goes away.

`RNAV_RS_WALK=1` forces the walk anywhere. `RNAV_RS_WALKCHECK=1` also walks
and checks each query's file set against the cache's (the mutation lists
run with it).
