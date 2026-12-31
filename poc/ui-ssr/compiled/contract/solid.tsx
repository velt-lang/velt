import { createSignal, type JSX } from "solid-js";
import { render } from "solid-js/web";

function Panel(props: { title: string; children: JSX.Element }) {
  const [open, setOpen] = createSignal(true);
  return (
    <section>
      <h2>{props.title}</h2>
      <button class="toggle" onClick={() => setOpen(!open())}>{open() ? "Close" : "Open"}</button>
      {open() ? props.children : null}
    </section>
  );
}

function Cart() {
  const [count, setCount] = createSignal(0);
  return (
    <Panel title={`Cart, ${count()}`}>
      <p class={count() > 1 ? "many" : "few"}>
        <b>{count()}</b>
        <button class="add" onClick={() => setCount(count() + 1)}>Add</button>
      </p>
    </Panel>
  );
}
(globalThis as any).start = (root: HTMLElement) => render(() => <Cart />, root);
