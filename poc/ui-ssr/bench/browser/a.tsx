import { computed, For, hydrate, signal, type Signal } from "ui";
import { items } from "./data";

// A row's element stays as long as its key does, so what can change in it is a signal.
interface Live { id: number; title: Signal<string>; likes: number }
const live = (n: number, from = 0): Live[] => items(n, from).map((x) => ({ id: x.id, title: signal(x.title), likes: x.likes }));

function Row({ item, mark }: { item: Live; mark: Signal<string> }) {
  const count = signal(item.likes);
  return (
    <li class="row">
      <a href={`/items/${item.id}`}>{item.title}</a>
      <span class="mark">{mark}</span>
      <button onClick={() => { count.value += 1; }}>♥ {count}</button>
    </li>
  );
}

function Level({ depth, leaf, at }: { depth: number; leaf: Signal<string>; at: number }) {
  return (
    <div class="level">
      {depth === 0 ? (at === 700 ? <b>{leaf}</b> : <b>leaf</b>) : <><Level depth={depth - 1} leaf={leaf} at={at * 2} /><Level depth={depth - 1} leaf={leaf} at={at * 2 + 1} /></>}
    </div>
  );
}

function Form() {
  const fields = Array.from({ length: 10 }, (_, i) => signal(`value ${i}`));
  const all = computed(() => fields.map((f) => f.value).join(", "));
  return (
    <form>
      <For each={fields.map((f, i) => ({ f, i }))} by={(x) => x.i}>
        {({ f, i }) => <label>Field {i} <input model={f} /></label>}
      </For>
      <p>{all}</p>
    </form>
  );
}

window.bench = {
  rows(root, n, take) {
    const rows = signal(live(n)), mark = signal("-"), q = signal("");
    const shown = computed(() => (q.value === "" ? rows.value : rows.value.filter((r) => r.title.value.includes(q.value))));
    const count = computed(() => shown.value.length);
    mount(() => (
      <section>
        <p>{count} rows</p>
        <ul><For each={shown} by={(r) => r.id}>{(r) => <Row item={r} mark={mark} />}</For></ul>
      </section>
    ), root, take);
    return {
      mark: (s) => { mark.value = s; },
      filter: (s) => { q.value = s; },
      tenth: () => { rows.value.forEach((r, i) => { if (i % 10 === 0) r.title.value += " !"; }); },
      swap: () => { const r = [...rows.value]; [r[1], r[r.length - 2]] = [r[r.length - 2], r[1]]; rows.value = r; },
      add: (n) => { rows.value = [...rows.value, ...live(n, rows.value.length)]; },
      clear: () => { rows.value = []; },
    };
  },
  tree(root) {
    const leaf = signal("leaf");
    mount(() => <Level depth={10} leaf={leaf} at={0} />, root, false);
    return (s) => { leaf.value = s; };
  },
  form(root) { mount(() => <Form />, root, false); },
};

function mount(app: () => any, root: HTMLElement, take: boolean) {
  hydrate(app, root, undefined, take);
}
