// sigx's benchmark pages as setup and render function.
import { component, type Child } from "ui";
import { scoreColor, type SmallPageData, type TableRow } from "./data";

const Card = component<{ title: string; children: Child }>((props) => {
  return () => (
    <section class="card">
      <h2>{props.title}</h2>
      <div class="card-body">{props.children}</div>
    </section>
  );
});

export const SmallPage = component<{ page: SmallPageData }>((props) => {
  return () => {
    const { page } = props;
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
  };
});

const Row = component<{ row: TableRow }>((props) => {
  return () => {
    const { row } = props;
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
  };
});

export const Table = component<{ rows: TableRow[] }>((props) => {
  return () => (
    <table class="data">
      <tbody>
        {props.rows.map((row) => (
          <Row row={row} />
        ))}
      </tbody>
    </table>
  );
});

export const Level = component<{ depth: number; branching: number }>((props) => {
  return () => (
    <div class={`lvl lvl-${props.depth}`}>
      {props.depth <= 1
        ? "leaf"
        : Array.from({ length: props.branching }, () => <Level depth={props.depth - 1} branching={props.branching} />)}
    </div>
  );
});

/** Level without setup: a plain function. */
export function PlainLevel({ depth, branching }: { depth: number; branching: number }) {
  return (
    <div class={`lvl lvl-${depth}`}>
      {depth <= 1
        ? "leaf"
        : Array.from({ length: branching }, () => <PlainLevel depth={depth - 1} branching={branching} />)}
    </div>
  );
}
