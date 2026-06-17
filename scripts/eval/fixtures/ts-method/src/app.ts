import { Counter } from "./counter";

export function run(): number {
    const c = Counter.create();
    c.current = 10;
    c.advance();
    return c.value() + c.current;
}
