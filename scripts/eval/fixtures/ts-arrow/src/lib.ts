export const compute = (x: number): number => x * 2;

export const tools = {
    helper(x: number): number { return x + 1; },
    nested: {
        deep(x: number): number { return x * 3; },
    },
};
