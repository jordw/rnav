// Optional return rename oracle. `findFirst` returns `?usize`; renamed
// def + call sites must remain consistent. Compile error on miss.

const std = @import("std");

fn findFirst(haystack: []const u8, needle: u8) ?usize {
    for (haystack, 0..) |c, i| {
        if (c == needle) return i;
    }
    return null;
}

pub fn main() !void {
    const a = findFirst("hello", 'l') orelse return error.NotFound;
    const b = findFirst("hello", 'z');
    if (a != 2) return error.WrongIdx;
    if (b != null) return error.UnexpectedHit;
}
