export function compute(x: number): number {
    return x * 2;
}

// Helper used internally with multi-callsite repetition.
export function helper(x: number): number {
    if (x === 0) return 0;
    if (x < 0) return helper(-x);
    return helper(x - 1) + 1;
}

// Pure free fn referenced only by name in a comment elsewhere.
export function noted(x: number): number {
    return x + 7;
}

// Reference-by-name target whose only mention is inside a quoted tag.
export function stringy(x: number): number {
    return x - 3;
}
