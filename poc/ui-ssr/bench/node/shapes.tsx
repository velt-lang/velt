// sigx's benchmark pages in sigx's own JSX, as an app writes them (compiled by esbuild to jsx()
// calls). usage: node shapes.mjs <shape> html | time <n>
import { component } from "sigx";
import { renderToString } from "@sigx/server-renderer/server";
import { scoreColor, smallPageData, tableRows, type SmallPageData, type TableRow } from "../velt/src/data";

const Card = component<{ title: string }>(({ props, slots }) => () => (
  <section class="card">
    <h2>{props.title}</h2>
    <div class="card-body">{slots.default?.()}</div>
  </section>
));

const smallPage = (d: SmallPageData) => (
  <div id="app">
    <header>
      <h1>{d.title}</h1>
      <nav>{d.navLinks.map((l) => <a key={l.href} href={l.href}>{l.label}</a>)}</nav>
    </header>
    <main>
      {d.cards.map((c, i) => (
        <Card key={String(i)} title={c.title}>{c.paragraphs.map((p, j) => <p key={String(j)}>{p}</p>)}</Card>
      ))}
    </main>
    <footer><p>{d.footer}</p></footer>
  </div>
);

const Row = component<{ row: TableRow }>(({ props }) => {
  const row = props.row;
  return () => (
    <tr class={row.active ? "row active" : "row"}>
      <td>{String(row.id)}</td>
      <td>{row.name}</td>
      <td>{row.email}</td>
      <td>{row.role}</td>
      <td><span style={`color:${scoreColor(row.score)};`}>{row.score.toFixed(2)}</span></td>
      <td>{row.active ? "yes" : "no"}</td>
    </tr>
  );
});

const Table = component<{ rows: TableRow[] }>(({ props }) => () => (
  <table class="data"><tbody>{props.rows.map((row) => <Row key={String(row.id)} row={row} />)}</tbody></table>
));

const Level = component<{ depth: number; branching: number }>(({ props }) => {
  const { depth, branching } = props;
  return (): any => (
    <div class={`lvl lvl-${depth}`}>
      {depth <= 1 ? "leaf" : Array.from({ length: branching }, (_, i) => <Level key={String(i)} depth={depth - 1} branching={branching} />)}
    </div>
  );
});

const small = smallPageData();
const rows = tableRows(1000);
const [shape, mode, count] = process.argv.slice(2);
const render = (): Promise<string> =>
  renderToString(shape === "small-page" ? smallPage(small) : shape === "large-table-1k" ? <Table rows={rows} /> : <Level depth={12} branching={3} />);

if (mode === "html") {
  process.stdout.write(await render());
} else {
  const n = Number(count);
  for (let i = 0; i < Math.max(5, n / 2); i++) await render();
  const times: number[] = [];
  for (let i = 0; i < n; i++) {
    const t = performance.now();
    await render();
    times.push(performance.now() - t);
  }
  times.sort((a, b) => a - b);
  console.log(`sigx-node ${shape} median ${times[Math.trunc(n / 2)].toFixed(4)} best ${times[0].toFixed(4)} ms`);
}
