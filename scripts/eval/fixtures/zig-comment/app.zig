// Comment-only oracle. Renaming `compute` must rewrite the def +
// call site, but must NOT rewrite the comment mention below.
// The comment word `compute` is intentionally placed to detect
// false-positive textual matches.

const std = @import("std");

// uses compute sometimes — this mention must NOT be rewritten.
fn compute(x: i32) i32 {
    return x * 2;
}

pub fn main() !void {
    // Calls compute once below.
    const result = compute(5);
    if (result != 10) return error.WrongResult;
}
