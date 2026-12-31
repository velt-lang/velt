import { component, defineApp, signal, type Define } from "sigx";

const Panel = component<Define.Prop<"title", string, true> & Define.Slot<"default">>(({ props, slots }) => {
  const state = signal({ open: true });
  return () => (
    <section>
      <h2>{props.title}</h2>
      <button class="toggle" onClick={() => { state.open = !state.open; }}>{state.open ? "Close" : "Open"}</button>
      {state.open ? slots.default() : null}
    </section>
  );
});

const Cart = component(() => {
  const state = signal({ count: 0 });
  return () => (
    <Panel title={`Cart, ${state.count}`}>
      <p class={state.count > 1 ? "many" : "few"}>
        <b>{state.count}</b>
        <button class="add" onClick={() => { state.count++; }}>Add</button>
      </p>
    </Panel>
  );
});
(globalThis as any).start = (root: HTMLElement) => defineApp(<Cart />).mount(root);
