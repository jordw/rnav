// Single-file many-calls oracle. `compute` is invoked many times.

const std = @import("std");

fn compute(x: i32) i32 {
    return x + 1;
}

pub fn main() !void {
    var total: i32 = 0;
    total += compute(1);
    total += compute(2);
    total += compute(3);
    total += compute(4);
    total += compute(5);
    total += compute(6);
    total += compute(7);
    total += compute(8);
    total += compute(9);
    total += compute(10);
    if (total != 65) return error.WrongTotal;
}
