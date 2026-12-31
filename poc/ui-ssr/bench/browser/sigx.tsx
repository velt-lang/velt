import { component, defineApp, signal } from "sigx";
import { items, type Item } from "./data";

const Row = component<{ item: Item; mark: { v: string } }>(({ props, signal }) => {
  const own = signal({ count: props.item.likes });
  return () => (
    <li class="row">
      <a href={`/items/${props.item.id}`}>{props.item.title}</a>
      <span class="mark">{props.mark.v}</span>
      <button onClick={() => { own.count += 1; }}>♥ {String(own.count)}</button>
    </li>
  );
});

const Level = component<{ depth: number; leaf: { v: string }; at: number }>(({ props }) => (): any => {
  const { depth, leaf, at } = props;
  return (
    <div class="level">
      {depth === 0 ? (at === 700 ? <b>{leaf.v}</b> : <b>leaf</b>) : <><Level depth={depth - 1} leaf={leaf} at={at * 2} /><Level depth={depth - 1} leaf={leaf} at={at * 2 + 1} /></>}
    </div>
  );
});

const Form = component(({ signal }) => {
  const f = signal({ fields: Array.from({ length: 10 }, (_, i) => `value ${i}`) });
  return () => (
    <form>
      {f.fields.map((v, i) => <label key={i}>Field {String(i)} <input value={v} onInput={(e: any) => { f.fields[i] = e.target.value; }} /></label>)}
      <p>{f.fields.join(", ")}</p>
    </form>
  );
});

window.bench = {
  rows(root, n) {
    const s = signal({ rows: items(n), q: "" }), mark = signal({ v: "-" });
    const Rows = component(() => () => {
      const shown = s.q === "" ? s.rows : s.rows.filter((r) => r.title.includes(s.q));
      return (
        <section>
          <p>{String(shown.length)} rows</p>
          <ul>{shown.map((r) => <Row key={r.id} item={r} mark={mark} />)}</ul>
        </section>
      );
    });
    defineApp(<Rows />).mount(root as any);
    return {
      mark: (v) => { mark.v = v; },
      filter: (v) => { s.q = v; },
      tenth: () => { s.rows = s.rows.map((r, i) => (i % 10 === 0 ? { ...r, title: `${r.title} !` } : r)); },
      swap: () => { const r = [...s.rows]; [r[1], r[r.length - 2]] = [r[r.length - 2], r[1]]; s.rows = r; },
      add: (n) => { s.rows = [...s.rows, ...items(n, s.rows.length)]; },
      clear: () => { s.rows = []; },
    };
  },
  tree(root) {
    const leaf = signal({ v: "leaf" });
    defineApp(<Level depth={10} leaf={leaf} at={0} />).mount(root as any);
    return (v) => { leaf.v = v; };
  },
  form(root) { defineApp(<Form />).mount(root as any); },
};
