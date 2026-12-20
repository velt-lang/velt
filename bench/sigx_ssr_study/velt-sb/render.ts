// The four scenarios of sigx's benchmarks/src/scenarios/build.ts, written as a sigx SSR compiler
// would emit them: each component keeps its `setup` (user code, run once per instance with
// `{ props, slots }`), and the render function it returns appends HTML strings to one buffer
// instead of building vnodes. Static markup is one string literal; dynamic text and attribute
// values go through `escapeHtml`; a component's hydration id is taken before its children
// (pre-order, as sigx's renderer does) and its `<!--$c:N-->` marker follows its HTML.
//
// Variant: velt/text StringBuilder as the buffer, one append per piece (Velt only).
// The output is byte-identical to sigx 1.0.x renderToString on Node, hydration markers included.

import { StringBuilder } from "velt/text";
import { scoreColor } from "./data.ts";
import type { TableRow, SmallPageData, CardData } from "./data.ts";
import { escapeHtml } from "./escape.ts";

/** One render's state: the HTML so far and the last component id. */
export class SSRBuf {
  sb: StringBuilder = new StringBuilder(4096);
  id: number = 0;
}

/** What a compiled render function is: it appends its HTML to the buffer. */
export type Render = (b: SSRBuf) => void;

export interface Slots {
  default: Render | null;
}


// --- components, compiled -------------------------------------------------------------------

interface CardProps {
  title: string;
}

function cardSetup(props: CardProps, slots: Slots): Render {
  const title = props.title;
  return (b: SSRBuf): void => {
    b.sb.append("<section class=\"card\"><h2>" + escapeHtml(title) + "</h2><div class=\"card-body\">");
    const d = slots.default;
    if (d != null) d(b);
    b.sb.append("</div></section>");
  };
}

function renderCard(b: SSRBuf, props: CardProps, slots: Slots): void {
  b.id += 1;
  const id = b.id;
  cardSetup(props, slots)(b);
  b.sb.append("<!--$c:");
  b.sb.append(String(id));
  b.sb.append("-->");
}

interface RowProps {
  row: TableRow;
}

function rowSetup(props: RowProps): Render {
  const row = props.row;
  return (b: SSRBuf): void => {
    b.sb.append("<tr class=\"");
    b.sb.append(escapeHtml(row.active ? "row active" : "row"));
    b.sb.append("\"><td>");
    b.sb.append(escapeHtml(String(row.id)));
    b.sb.append("</td><td>");
    b.sb.append(escapeHtml(row.name));
    b.sb.append("</td><td>");
    b.sb.append(escapeHtml(row.email));
    b.sb.append("</td><td>");
    b.sb.append(escapeHtml(row.role));
    b.sb.append("</td><td><span style=\"color:");
    b.sb.append(escapeHtml(scoreColor(row.score)));
    b.sb.append(";\">");
    b.sb.append(escapeHtml(row.score.toFixed(2)));
    b.sb.append("</span></td><td>");
    b.sb.append(escapeHtml(row.active ? "yes" : "no"));
    b.sb.append("</td></tr>");
  };
}

function renderRow(b: SSRBuf, props: RowProps): void {
  b.id += 1;
  const id = b.id;
  rowSetup(props)(b);
  b.sb.append("<!--$c:");
  b.sb.append(String(id));
  b.sb.append("-->");
}

interface TableProps {
  rows: TableRow[];
}

function tableSetup(props: TableProps): Render {
  const rows = props.rows;
  return (b: SSRBuf): void => {
    b.sb.append("<table class=\"data\"><tbody>");
    for (const row of rows) renderRow(b, { row: row });
    b.sb.append("</tbody></table>");
  };
}

function renderTable(b: SSRBuf, props: TableProps): void {
  b.id += 1;
  const id = b.id;
  tableSetup(props)(b);
  b.sb.append("<!--$c:");
  b.sb.append(String(id));
  b.sb.append("-->");
}

interface LevelProps {
  depth: number;
  branching: number;
}

function levelSetup(props: LevelProps): Render {
  const depth = props.depth;
  const branching = props.branching;
  return (b: SSRBuf): void => {
    b.sb.append("<div class=\"");
    b.sb.append(escapeHtml("lvl lvl-" + depth));
    b.sb.append("\">");
    if (depth <= 1) {
      b.sb.append("leaf");
    } else {
      for (let i = 0; i < branching; i++) renderLevel(b, { depth: depth - 1, branching: branching });
    }
    b.sb.append("</div>");
  };
}

function renderLevel(b: SSRBuf, props: LevelProps): void {
  b.id += 1;
  const id = b.id;
  levelSetup(props)(b);
  b.sb.append("<!--$c:");
  b.sb.append(String(id));
  b.sb.append("-->");
}

function paragraphsSlot(c: CardData): Render {
  return (b: SSRBuf): void => {
    for (const p of c.paragraphs) b.sb.append("<p>" + escapeHtml(p) + "</p>");
  };
}

function renderSmallPage(b: SSRBuf, d: SmallPageData): void {
  b.sb.append("<div id=\"app\"><header><h1>" + escapeHtml(d.title) + "</h1><nav>");
  for (const l of d.navLinks) b.sb.append("<a href=\"" + escapeHtml(l.href) + "\">" + escapeHtml(l.label) + "</a>");
  b.sb.append("</nav></header><main>");
  for (const c of d.cards) renderCard(b, { title: c.title }, { default: paragraphsSlot(c) });
  b.sb.append("</main><footer><p>" + escapeHtml(d.footer) + "</p></footer></div>");
}

export interface Inputs {
  small: SmallPageData;
  rows1k: TableRow[];
  rows10k: TableRow[];
}

/** Renders one scenario to a string, as renderToString(build(scenario)) does. */
export function renderScenario(scenario: string, inp: Inputs): string {
  const b = new SSRBuf();
  if (scenario == "small-page") renderSmallPage(b, inp.small);
  else if (scenario == "large-table-1k") renderTable(b, { rows: inp.rows1k });
  else if (scenario == "large-table") renderTable(b, { rows: inp.rows10k });
  else renderLevel(b, { depth: 12, branching: 3 });
  return b.sb.take();
}

