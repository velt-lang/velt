class Table {
  rows = [];
  names = [];
  top = { name: "" };
  title = "";
}
const table = new Table();
function fill(t, word) {
  const text = (part) => word + " " + part + ", a text of more than twenty-three bytes";
  t.rows = [{ name: text("row"), note: text("note") }];
  t.names = [text("element")];
  t.top = { name: text("top"), note: text("top note") };
  t.title = text("title");
}
class Ring {
  me = null;
  [Symbol.dispose]() {
    // In place too: the arrays and objects are the same ones.
    table.rows[0] = { name: "second row, a text of more than twenty-three bytes" };
    table.names[0] = "second element, a text of more than twenty-three bytes";
    table.top.name = "second top, a text of more than twenty-three bytes";
    fill(table, "third");
  }
}
class Plain {
  me = null;
}
function plain() {
  const p = new Plain();
  p.me = p;
  return p.me === null ? 1 : 0;
}
function byField(t) {
  const s = t.title;
  const p = new Plain();
  p.me = p;
  return s + "|" + ("another text of this length " + t.names.length).length;
}
function byModule() {
  const s = table.title;
  const p = new Plain();
  p.me = p;
  return s + "|" + ("another text of this length " + table.names.length).length;
}
function byElement(t) {
  const s = t.names[0];
  const n = plain();
  return s + "|" + ("another text of this length " + n).length;
}
function byPath(t) {
  const s = t.rows[0].name;
  const top = t.top.name;
  const n = plain();
  return s + "|" + top + ("another text of this length " + n).length;
}
function byDefault(t) {
  const s = t.rows[0].note ?? "none";
  const { note = "none" } = t.top;
  const n = plain();
  return s + "|" + note + ("another text of this length " + n).length;
}
function byLoop(t) {
  let out = "";
  for (const row of t.rows) {
    const s = row.name;
    const note = row.note ?? "none";
    const n = plain();
    out += s + "|" + note + ("another text of this length " + n).length;
  }
  return out;
}
function byCallback(t) {
  const s = t.title;
  const name = t.rows[0].name;
  const all = [1, 2].map((x) => x + plain());
  return s + "|" + name + ("another text of this length " + all.length).length;
}
function byName(name, title) {
  const n = plain();
  return name + "|" + title + ("another text of this length " + n).length;
}
const reads = [
  ["field", () => byField(table)],
  ["module", () => byModule()],
  ["element", () => byElement(table)],
  ["path", () => byPath(table)],
  ["default", () => byDefault(table)],
  ["loop", () => byLoop(table)],
  ["callback", () => byCallback(table)],
  ["passed", () => byName(table.rows[0].name, table.title)],
];
for (const [name, read] of reads) {
  let wrong = 0;
  let said = "";
  for (let i = 0; i < 10_000; i++) {
    for (let k = 0; k < 2; k++) {
      const r = new Ring();
      r.me = r;
    }
    fill(table, "first");
    const now = read();
    if (i === 0)
      said = now;
    if (now !== said)
      wrong++;
  }
  console.log(name, wrong, said);
}
