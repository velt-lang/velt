import { component, mount, signal, type Signal } from "ui";
import { items, type Item } from "./data";

const Row = component<{ item: Item; mark: Signal<string> }>((props) => {
  const count = signal(props.item.likes);
  return () => (
    <li class="row">
      <a href={`/items/${props.item.id}`}>{props.item.title}</a>
      <span class="mark">{props.mark.value}</span>
      <button onClick={() => { count.value += 1; }}>♥ {count.value}</button>
    </li>
  );
});

const Level = component<{ depth: number; leaf: Signal<string>; at: number }>((props) => () => {
  const { depth, leaf, at } = props;
  return (
    <div class="level">
      {depth === 0 ? (at === 700 ? <b>{leaf.value}</b> : <b>leaf</b>) : <><Level depth={depth - 1} leaf={leaf} at={at * 2} /><Level depth={depth - 1} leaf={leaf} at={at * 2 + 1} /></>}
    </div>
  );
});

// Without setup a component may be a plain function.
function Plain({ depth, leaf, at }: { depth: number; leaf: Signal<string>; at: number }) {
  return (
    <div class="level">
      {depth === 0 ? (at === 700 ? <b>{leaf.value}</b> : <b>leaf</b>) : <><Plain depth={depth - 1} leaf={leaf} at={at * 2} /><Plain depth={depth - 1} leaf={leaf} at={at * 2 + 1} /></>}
    </div>
  );
}

const Form = component(() => {
  const fields = Array.from({ length: 10 }, (_, i) => signal(`value ${i}`));
  return () => (
    <form>
      {fields.map((f, i) => <label key={i}>Field {i} <input model={f} /></label>)}
      <p>{fields.map((f) => f.value).join(", ")}</p>
    </form>
  );
});

window.bench = {
  rows(root, n, take) {
    const rows = signal(items(n)), mark = signal("-"), q = signal("");
    const Rows = component(() => () => {
      const shown = q.value === "" ? rows.value : rows.value.filter((r) => r.title.includes(q.value));
      return (
        <section>
          <p>{shown.length} rows</p>
          <ul>{shown.map((r) => <Row key={r.id} item={r} mark={mark} />)}</ul>
        </section>
      );
    });
    mount(Rows, root, take);
    return {
      mark: (s) => { mark.value = s; },
      filter: (s) => { q.value = s; },
      tenth: () => { rows.value = rows.value.map((r, i) => (i % 10 === 0 ? { ...r, title: `${r.title} !` } : r)); },
      swap: () => { const r = [...rows.value]; [r[1], r[r.length - 2]] = [r[r.length - 2], r[1]]; rows.value = r; },
      add: (n) => { rows.value = [...rows.value, ...items(n, rows.value.length)]; },
      clear: () => { rows.value = []; },
    };
  },
  tree(root) {
    const leaf = signal("leaf");
    mount(component(() => () => <Level depth={10} leaf={leaf} at={0} />), root, false);
    return (s) => { leaf.value = s; };
  },
  plain(root) {
    const leaf = signal("leaf");
    mount(() => <Plain depth={10} leaf={leaf} at={0} />, root, false);
    return (s) => { leaf.value = s; };
  },
  form(root) { mount(Form, root, false); },
};
