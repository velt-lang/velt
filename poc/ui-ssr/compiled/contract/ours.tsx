import { component, mount, signal } from "ui";
import type { Child } from "ui";

const Panel = component<{ title: string; children: Child }>((props) => {
  const open = signal(true);
  return () => (
    <section>
      <h2>{props.title}</h2>
      <button class="toggle" onClick={() => { open.value = !open.value; }}>{open.value ? "Close" : "Open"}</button>
      {open.value ? props.children : null}
    </section>
  );
});

const Cart = component(() => {
  const count = signal(0);
  return () => (
    <Panel title={`Cart, ${count.value}`}>
      <p class={count.value > 1 ? "many" : "few"}>
        <b>{count.value}</b>
        <button class="add" onClick={() => { count.value += 1; }}>Add</button>
      </p>
    </Panel>
  );
});
(globalThis as any).start = (root: HTMLElement) => mount(Cart, root);
