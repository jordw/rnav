import { identity, Box } from "./lib";

export function run(): number {
    const a = identity<number>(5);
    const b: Box<string> = new Box<string>("hi");
    return a + b.unwrap().length;
}
