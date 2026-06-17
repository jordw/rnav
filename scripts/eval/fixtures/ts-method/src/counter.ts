export class Counter {
    private v: number = 0;
    static defaultStep: number = 1;

    value(): number { return this.v; }

    get current(): number { return this.v; }
    set current(n: number) { this.v = n; }

    static create(): Counter { return new Counter(); }

    private bump(): void { this.v += Counter.defaultStep; }

    advance(): void { this.bump(); }
}
