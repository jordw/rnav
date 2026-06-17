import { compute, tools } from "./lib";

export function run(): number {
    return compute(5) + tools.helper(2) + tools.nested.deep(1);
}
