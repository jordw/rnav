const S = struct (u8) {
    x: u8,
    fn m() void {}
};
const E = error (x) {A};
const U = union(enum) { a: u8 };
const T = struct(
