// b.tsx in a program where another renderer has shown and changed 200 rows too: no call in the
// core has one target any more.
import "./b";
import { Elsewhere, elsewhere } from "./elsewhere";
import { component, signal } from "ui";
import { child, part } from "ui/block";
import { Cursor } from "../../b/ui/browser/core/renderer";

const n = signal(0);
const Row = component<{ i: number }>((props) => () => <li class={n.value % 2 ? "a" : "b"}>{props.i} {n.value}</li>);
const App = component(() => () => <ul>{Array.from({ length: 200 }, (_, i) => <Row key={(i * (n.value + 1)) % 211} i={i} />)}</ul>);
const root = new Elsewhere("", "");
part(child(App, {}), new Cursor(elsewhere, root, null, false));
for (let i = 1; i <= 20; i++) { n.value = i; await null; }
if (root.kids[0].kids.length !== 200 || root.kids[0].kids[3].kids[0].words !== "3") throw new Error("the other renderer shows something else");
