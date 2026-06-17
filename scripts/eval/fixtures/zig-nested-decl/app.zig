// Nested top-level decl chain rename oracle.
// `Outer` is `const ... = struct { fn foo() ... }`; rename
// must work on the inner method and on the outer struct alias.

const std = @import("std");

const Outer = struct {
    pub fn greet() i32 {
        return 7;
    }
};

pub fn main() !void {
    if (Outer.greet() != 7) return error.WrongGreet;
}
