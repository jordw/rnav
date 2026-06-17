// Ambiguous-name oracle. Two structs each have a `value` field, and
// each have a `getValue` method. Renaming `Box.getValue` must
// rewrite the Box def + Box call sites, but must NOT touch
// `Bag.getValue` or its callers.

const std = @import("std");

const Box = struct {
    value: i32,

    pub fn getValue(self: Box) i32 {
        return self.value;
    }
};

const Bag = struct {
    value: i32,

    pub fn getValue(self: Bag) i32 {
        return self.value + 1;
    }
};

pub fn main() !void {
    const b = Box{ .value = 5 };
    const g = Bag{ .value = 5 };
    if (b.getValue() != 5) return error.WrongBox;
    if (g.getValue() != 6) return error.WrongBag;
}
