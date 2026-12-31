// Ordinary mistakes in model B; the development build must name each.
import { component, computed, mount, signal, untrack } from "ui";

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
// A computed made in setup follows the props; what setup took out of them does not, and is named.
const given = signal(1);
const Taken = component<{ size: number }>((props) => {
  const { size } = props;
  const twice = computed(() => props.size * 2);
  const start = untrack(() => props.size); // meant: not named
  return () => <p id="taken">{size}|{props.size}|{twice.value}|{start}</p>;
});
const Holder = component(() => () => <div><button id="more" onClick={() => { given.value += 1; }}>more</button><Taken size={given.value} /></div>);
mount(component(() => () => <div><Twice /><NoKeys /><Writes /><Holder /></div>), document.getElementById("app")!);
