//! rnav Rust-port spike. See MEMO.md for the question this answers.
//!
//! * `gomatch`   — Go's path/filepath.Match, byte-for-byte.
//! * `gitignore` — internal/codeindex/walk/gitignore.go.
//! * `walk`      — internal/codeindex/walk/walk.go (RepoFiles).
//! * `trigram`   — store.ExtractTrigrams + BuildPostings (cold index core).
pub mod gitignore;
pub mod gomatch;
pub mod trigram;
pub mod walk;
