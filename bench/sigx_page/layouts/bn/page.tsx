import { component, signal } from "@sigx/runtime-core";
import { computed } from "@sigx/reactivity";
import { renderToString } from "@sigx/server-renderer/server";

interface Line { id: number; name: string; price: number; count: number }

const Row = component<{ line: Line }>((ctx) => {
  const state = signal({ count: ctx.props.line.count });
  const total = computed(() => state.count * ctx.props.line.price);
  state.count += 1;
  return () => (
    <tr class={total.value > 50 ? "big" : "small"}>
      <td>{ctx.props.line.name}</td>
      <td>{state.count}</td>
      <td>{total.value}</td>
    </tr>
  );
});

const Cart = component<{ user: string; lines: Line[] }>((ctx) => {
  const open = signal({ shown: true, title: "Cart of " + ctx.props.user });
  const sum = computed(() => ctx.props.lines.reduce((s, l) => s + l.price * l.count, 0));
  return () => (
    <div class="cart">
      <h1>{open.title}</h1>
      <table>{ctx.props.lines.map((l) => <Row line={l} />)}</table>
      <p>{sum.value}</p>
    </div>
  );
});

export async function renderCart(user: string, n: number): Promise<string> {
  const lines: Line[] = [];
  for (let i = 0; i < n; i++) {
    lines.push({ id: i, name: "item " + i, price: i * 3 + 1, count: i % 4 + 1 });
  }
  return await renderToString(<Cart user={user} lines={lines} />);
}
