// sigx's benchmark pages (benchmarks/src/scenarios/build.ts), written with this library.
import { component, type Child } from "ui";
import { scoreColor, type SmallPageData, type TableRow } from "./data";

function Card(props: { title: string; children: Child }) {
  return (
    <section class="card">
      <h2>{props.title}</h2>
      <div class="card-body">{props.children}</div>
    </section>
  );
}

export function SmallPage({ page }: { page: SmallPageData }) {
  return (
    <div id="app">
      <header>
        <h1>{page.title}</h1>
        <nav>
          {page.navLinks.map((l) => (
            <a href={l.href}>{l.label}</a>
          ))}
        </nav>
      </header>
      <main>
        {page.cards.map((c) => (
          <Card title={c.title}>
            {c.paragraphs.map((p) => (
              <p>{p}</p>
            ))}
          </Card>
        ))}
      </main>
      <footer>
        <p>{page.footer}</p>
      </footer>
    </div>
  );
}

function Row({ row }: { row: TableRow }) {
  return (
    <tr class={row.active ? "row active" : "row"}>
      <td>{row.id}</td>
      <td>{row.name}</td>
      <td>{row.email}</td>
      <td>{row.role}</td>
      <td>
        <span style={`color:${scoreColor(row.score)};`}>{row.score.toFixed(2)}</span>
      </td>
      <td>{row.active ? "yes" : "no"}</td>
    </tr>
  );
}

export function Table({ rows }: { rows: TableRow[] }) {
  return (
    <table class="data">
      <tbody>
        {rows.map((row) => (
          <Row row={row} />
        ))}
      </tbody>
    </table>
  );
}

export function Level({ depth, branching }: { depth: number; branching: number }) {
  return (
    <div class={`lvl lvl-${depth}`}>
      {depth <= 1
        ? "leaf"
        : Array.from({ length: branching }, () => <Level depth={depth - 1} branching={branching} />)}
    </div>
  );
}

// The same row as a component that takes its page's `Cx`.
function CxRow({ row }: { row: TableRow }) {
  return component((cx) => <Row row={row} />);
}

export function CxTable({ rows }: { rows: TableRow[] }) {
  return (
    <table class="data">
      <tbody>
        {rows.map((row) => (
          <CxRow row={row} />
        ))}
      </tbody>
    </table>
  );
}
