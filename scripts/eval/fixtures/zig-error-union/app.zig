// Error-union rename oracle. `parse` returns `!u32` and is invoked
// via `try parse(...)`. Rename must rewrite both the def and the
// `try` call sites. Compile error on miss.

const std = @import("std");

fn parse(s: []const u8) !u32 {
    if (s.len == 0) return error.Empty;
    return @intCast(s.len);
}

pub fn main() !void {
    const a = try parse("hi");
    const b = try parse("world");
    if (a + b != 7) return error.WrongLen;
}
