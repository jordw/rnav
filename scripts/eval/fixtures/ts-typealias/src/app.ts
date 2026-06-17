import { UserId, Pair, asUserId } from "./lib";

export function run(): number {
    const u: UserId = asUserId(42);
    const p: Pair = { a: 1, b: 2 };
    return u + p.a + p.b;
}
