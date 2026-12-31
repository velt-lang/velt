// Ordinary mistakes in model B; the development build must name each.
import { component, mount, signal } from "ui";

const Twice = component(() => {
  const count = signal(1);
  const early = count.value; // read in setup: never changes
  return () => <button id="early" onClick={() => { count.value += 1; }}>{early}|{count.value}</button>;
});
const list = signal(["a", "b"]);
const NoKeys = component(() => () => <ul>{list.value.map((s) => <li>{s}</li>)}</ul>);
const n = signal(0), other = signal(0);
const Writes = component(() => () => {
  other.value = n.value + 1; // written while rendering
  return <p>{other.value}</p>;
});
mount(component(() => () => <div><Twice /><NoKeys /><Writes /></div>), document.getElementById("app")!);
