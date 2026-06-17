export enum Color {
    Red,
    Green,
    Blue,
}

export function describe(c: Color): string {
    if (c === Color.Red) return "red";
    if (c === Color.Green) return "green";
    return "blue";
}
