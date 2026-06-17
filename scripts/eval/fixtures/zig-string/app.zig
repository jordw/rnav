// String-literal oracle. Renaming `compute` must rewrite the def +
// call site, but must NOT rewrite the string-literal mention.

const std = @import("std");

fn compute(x: i32) i32 {
    return x * 2;
}

const description: []const u8 = "compute doubles its input";

pub fn main() !void {
    const result = compute(5);
    if (result != 10) return error.WrongResult;
    if (description.len == 0) return error.EmptyDesc;
}
