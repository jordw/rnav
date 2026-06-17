// Anonymous-struct caller rename oracle. `Point` is constructed
// inline via `.{ .x = ..., .y = ... }`; renaming the function
// `dist` that consumes a Point must rewrite def + caller sites.

const std = @import("std");

const Point = struct {
    x: i32,
    y: i32,
};

fn dist(p: Point) i32 {
    return p.x * p.x + p.y * p.y;
}

pub fn main() !void {
    const a = dist(.{ .x = 3, .y = 4 });
    const b = dist(.{ .x = 0, .y = 5 });
    if (a != 25) return error.WrongA;
    if (b != 25) return error.WrongB;
}
