export function identity<T>(x: T): T {
    return x;
}

export class Box<T> {
    constructor(public value: T) {}
    unwrap(): T { return this.value; }
}
