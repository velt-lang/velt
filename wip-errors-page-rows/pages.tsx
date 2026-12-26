// The two pages the benchmark serves, written once for Velt, Node and Bun (sigx 1.0.2).
// - `LargeTable`: js-framework-benchmark's table, 1,000 rows of four cells each.
// - `SmallPage`: a header, navigation, a card and a ten-item list.
// The data is built from a fixed seed, so every runtime renders the same bytes.
import { component } from "@sigx/runtime-core";

const ADJECTIVES = ["pretty", "large", "big", "small", "tall", "short", "long", "handsome", "plain",
  "quaint", "clean", "elegant", "easy", "angry", "crazy", "helpful", "mushy", "odd", "unsightly",
  "adorable", "important", "inexpensive", "cheap", "expensive", "fancy"];
const COLOURS = ["red", "yellow", "blue", "green", "pink", "brown", "purple", "brown", "white",
  "black", "orange"];
const NOUNS = ["table", "chair", "house", "bbq", "desk", "car", "pony", "cookie", "sandwich",
  "burger", "pizza", "mouse", "keyboard"];

export interface Row {
  id: number;
  label: string;
}

/** `count` rows with labels from a linear congruential generator seeded with 42. */
export function buildRows(count: number): Row[] {
  const rows: Row[] = [];
  let seed = 42;
  const next = (n: number): number => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed % n;
  };
  for (let i = 0; i < count; i++) {
    const label = `${ADJECTIVES[next(ADJECTIVES.length)]} ${COLOURS[next(COLOURS.length)]} ${NOUNS[next(NOUNS.length)]}`;
    rows.push({ id: i + 1, label });
  }
  return rows;
}

export const TableRow = component<{ row: Row; selected: boolean }>((ctx) => {
  return () => (
    <tr class={ctx.props.selected ? "danger" : ""}>
      <td class="col-md-1">{ctx.props.row.id}</td>
      <td class="col-md-4">
        <a>{ctx.props.row.label}</a>
      </td>
      <td class="col-md-1">
        <a>
          <span class="glyphicon glyphicon-remove" aria-hidden="true"></span>
        </a>
      </td>
      <td class="col-md-6"></td>
    </tr>
  );
});

export const LargeTable = component<{ rows: Row[]; selected: number }>((ctx) => {
  return () => (
    <div class="container">
      <div class="jumbotron">
        <div class="row">
          <div class="col-md-6">
            <h1>sigx keyed</h1>
          </div>
        </div>
      </div>
      <table class="table table-hover table-striped test-data">
        <tbody>
          {ctx.props.rows.map((row) => (
            <TableRow row={row} selected={row.id === ctx.props.selected} />
          ))}
        </tbody>
      </table>
    </div>
  );
});

export interface Item {
  title: string;
  href: string;
  note: string;
}

export function buildItems(): Item[] {
  const items: Item[] = [];
  for (let i = 0; i < 10; i++) {
    items.push({ title: `Item ${i + 1}`, href: `/items/${i + 1}`, note: `Note & detail <${i}>` });
  }
  return items;
}

export const Card = component<{ title: string; count: number }>((ctx) => {
  const open = ctx.signal(true);
  return () => (
    <section class={open.value ? "card open" : "card"}>
      <h2>{ctx.props.title}</h2>
      <p>
        This card has {ctx.props.count} items and a signal that is {open.value ? "open" : "closed"}.
      </p>
    </section>
  );
});

export const SmallPage = component<{ user: string; items: Item[] }>((ctx) => {
  return () => (
    <div id="app">
      <header>
        <h1>Hello, {ctx.props.user}</h1>
        <nav>
          <a href="/">Home</a>
          <a href="/about">About</a>
          <a href="/blog">Blog</a>
          <a href="/docs">Docs</a>
          <a href="/contact">Contact</a>
        </nav>
      </header>
      <main>
        <Card title="Summary" count={ctx.props.items.length} />
        <ul class="items">
          {ctx.props.items.map((item) => (
            <li>
              <a href={item.href}>{item.title}</a>
              <span class="note">{item.note}</span>
            </li>
          ))}
        </ul>
      </main>
      <footer>
        <p>© 2026 Example</p>
      </footer>
    </div>
  );
});
