// Minimal JSX typings so tsc accepts <Foo /> without React.
declare global {
    namespace JSX {
        interface IntrinsicElements { [k: string]: any }
        interface Element { type: any; props: any }
        interface ElementClass { render(): any }
    }
}
export {};
