import { Color, describe } from "./lib";

export function run(): string {
    const c: Color = Color.Green;
    return describe(c);
}
