export interface IGreeter {
    greet(): string;
}

export class Hi implements IGreeter {
    greet(): string { return "hi"; }
}

export class Loud extends Hi {
    greet(): string { return "HI!"; }
}

// Concrete class with a subclass override (no interface).
export class Animal {
    speak(): string { return "..."; }
}

export class Dog extends Animal {
    speak(): string { return "woof"; }
}
