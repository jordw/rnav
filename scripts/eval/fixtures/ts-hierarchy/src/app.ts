import { IGreeter, Hi, Loud, Animal, Dog } from "./greeter";

export function run(): string {
    const g: IGreeter = new Hi();
    const l: Loud = new Loud();
    const a: Animal = new Animal();
    const d: Dog = new Dog();
    return g.greet() + " " + l.greet() + " " + a.speak() + " " + d.speak();
}
