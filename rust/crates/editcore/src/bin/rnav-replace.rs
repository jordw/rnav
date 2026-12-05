//! `rnav-replace plan|commit replace …`: the Rust port of rnav's replace
//! commands, for the differential oracle against the Go binary.
fn main() {
    use std::os::unix::ffi::OsStringExt;
    let args: Vec<Vec<u8>> = std::env::args_os().skip(1).map(|a| a.into_vec()).collect();
    std::process::exit(editcore::cli::main(args));
}
