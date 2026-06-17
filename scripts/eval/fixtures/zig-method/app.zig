// Same-file struct rename oracle. The def lives inside
// `const Counter = struct { ... }`; rename must rewrite the def
// plus both `c.bump(...)` callers. Compile error on miss.

const std = @import("std");

const Counter = struct {
    value: i32,

    pub fn bump(self: *Counter, by: i32) void {
        self.value += by;
    }

    pub fn double(self: *Counter) void {
        self.value *= 2;
    }
};

// Tagged union (sum type) — exercises union(enum) rename target.
const Op = union(enum) {
    add: i32,
    sub: i32,
    mul: i32,
};

fn applyOp(c: *Counter, op: Op) void {
    switch (op) {
        .add => |n| c.bump(n),
        .sub => |n| c.bump(-n),
        .mul => c.double(),
    }
}

// Packed struct — exercises packed struct rename target.
const Flags = packed struct {
    a: bool,
    b: bool,
    c: bool,
    _pad: u5 = 0,
};

fn flagCount(f: Flags) u32 {
    var n: u32 = 0;
    if (f.a) n += 1;
    if (f.b) n += 1;
    if (f.c) n += 1;
    return n;
}

pub fn main() !void {
    var c = Counter{ .value = 0 };
    c.bump(5);
    c.bump(3);
    c.double();
    if (c.value != 16) return error.WrongResult;

    applyOp(&c, .{ .add = 4 });
    applyOp(&c, .{ .sub = 10 });
    applyOp(&c, .{ .mul = 0 });
    if (c.value != 20) return error.WrongOp;

    const f = Flags{ .a = true, .b = false, .c = true };
    if (flagCount(f) != 2) return error.WrongFlags;
}
