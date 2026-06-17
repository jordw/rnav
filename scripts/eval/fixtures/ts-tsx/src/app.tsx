import { Greeting } from "./components";
import { Banner } from "./banner";

export function run(): JSX.Element {
    return <div><Greeting name="world" /><Banner /></div>;
}
