// The four scenarios of sigx's benchmarks/src/scenarios/build.ts, written as a sigx SSR compiler
// would emit them: each component keeps its `setup` (user code, run once per instance with
// `{ props, slots }`), and the render function it returns appends HTML strings to one buffer
// instead of building vnodes. Static markup is one string literal; dynamic text and attribute
// values go through `escapeHtml`; a component's hydration id is taken before its children
// (pre-order, as sigx's renderer does) and its `<!--$c:N-->` marker follows its HTML.
//
// The output is byte-identical to sigx 1.0.x renderToString on Node, hydration markers included.

import { scoreColor } from "./data.ts";
import type { TableRow, SmallPageData, CardData } from "./data.ts";
import { escapeHtml } from "./escape.ts";

/** One render's state: the HTML so far and the last component id. */
export class SSRBuf {
  out: string = "";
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
    b.out += "<section class=\"card\"><h2>" + escapeHtml(title) + "</h2><div class=\"card-body\">";
    const d = slots.default;
    if (d != null) d(b);
    b.out += "</div></section>";
  };
}

function renderCard(b: SSRBuf, props: CardProps, slots: Slots): void {
  b.id += 1;
  const id = b.id;
  cardSetup(props, slots)(b);
  b.out += "<!--$c:" + id + "-->";
}

interface RowProps {
  row: TableRow;
}

function rowSetup(props: RowProps): Render {
  const row = props.row;
  return (b: SSRBuf): void => {
    b.out += "<tr class=\"" + escapeHtml(row.active ? "row active" : "row") + "\"><td>" + escapeHtml(String(row.id))
      + "</td><td>" + escapeHtml(row.name) + "</td><td>" + escapeHtml(row.email) + "</td><td>" + escapeHtml(row.role)
      + "</td><td><span style=\"color:" + escapeHtml(scoreColor(row.score)) + ";\">" + escapeHtml(row.score.toFixed(2))
      + "</span></td><td>" + escapeHtml(row.active ? "yes" : "no") + "</td></tr>";
  };
}

function renderRow(b: SSRBuf, props: RowProps): void {
  b.id += 1;
  const id = b.id;
  rowSetup(props)(b);
  b.out += "<!--$c:" + id + "-->";
}

interface TableProps {
  rows: TableRow[];
}

function tableSetup(props: TableProps): Render {
  const rows = props.rows;
  return (b: SSRBuf): void => {
    b.out += "<table class=\"data\"><tbody>";
    for (const row of rows) renderRow(b, { row: row });
    b.out += "</tbody></table>";
  };
}

function renderTable(b: SSRBuf, props: TableProps): void {
  b.id += 1;
  const id = b.id;
  tableSetup(props)(b);
  b.out += "<!--$c:" + id + "-->";
}

interface LevelProps {
  depth: number;
  branching: number;
}

function levelSetup(props: LevelProps): Render {
  const depth = props.depth;
  const branching = props.branching;
  return (b: SSRBuf): void => {
    b.out += "<div class=\"" + escapeHtml("lvl lvl-" + depth) + "\">";
    if (depth <= 1) {
      b.out += "leaf";
    } else {
      for (let i = 0; i < branching; i++) renderLevel(b, { depth: depth - 1, branching: branching });
    }
    b.out += "</div>";
  };
}

function renderLevel(b: SSRBuf, props: LevelProps): void {
  b.id += 1;
  const id = b.id;
  levelSetup(props)(b);
  b.out += "<!--$c:" + id + "-->";
}

function paragraphsSlot(c: CardData): Render {
  return (b: SSRBuf): void => {
    for (const p of c.paragraphs) b.out += "<p>" + escapeHtml(p) + "</p>";
  };
}

function renderSmallPage(b: SSRBuf, d: SmallPageData): void {
  b.out += "<div id=\"app\"><header><h1>" + escapeHtml(d.title) + "</h1><nav>";
  for (const l of d.navLinks) b.out += "<a href=\"" + escapeHtml(l.href) + "\">" + escapeHtml(l.label) + "</a>";
  b.out += "</nav></header><main>";
  for (const c of d.cards) renderCard(b, { title: c.title }, { default: paragraphsSlot(c) });
  b.out += "</main><footer><p>" + escapeHtml(d.footer) + "</p></footer></div>";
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
  return b.out;
}

