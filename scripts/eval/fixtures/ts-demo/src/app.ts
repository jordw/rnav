import { compute, helper } from "./lib";

// see noted() in lib for the +7 logic.
// noted is intentionally referenced only by name in this comment.
export function run(): number {
    // String mention of stringy: "stringy" — must NOT be rewritten.
    const tag = "stringy";
    return compute(5) + helper(3) + tag.length;
}
