// Node twin of predicate_object_through_any.velt.
function cell(value) {
  return { isCell: true, value };
}
function isCell(v) {
  return v !== null && typeof v === "object" && "isCell" in v;
}
function show(c) {
  if (c == null || typeof c === "boolean") {
    return "nothing";
  }
  if (isCell(c)) {
    return "cell of " + show(c.value);
  }
  if (typeof c === "string" || typeof c === "number") {
    return "text " + c;
  }
  if (Array.isArray(c)) {
    return "[" + c.map(show).join("; ") + "]";
  }
  return "node " + c.type;
}
function first(c) {
  return isCell(c) ? `cell ${c.value}` : typeof c === "string" ? c : `node ${c.type}`;
}
const props = {
  text: "a",
  count: 3,
  cell: cell("b"),
  nested: cell(cell(4)),
  node: { type: "p", dom: null },
  list: ["c", cell("d"), { type: "i", dom: null }, null],
  none: null
};
for (const k of ["text", "count", "cell", "nested", "node", "list", "none"]) {
  console.log(k + ": " + show(props[k]));
}
console.log(first(props.cell), first(props.node), first(props.text));
function wrong(v) {
  return v === "liar";
}
function told(c) {
  return wrong(c) ? String(c.value) : "no";
}
console.log(told("liar"), told("x"));
function isCount(v) {
  return isCell(v) && typeof v.value === "number";
}
const held = /* @__PURE__ */ new Map();
function bump(c) {
  if (isCount(c)) {
    c.value++;
    c.value += 10;
    held.set("last", c);
  }
}
const count = { isCell: true, value: 1 };
const entries = { isCell: true, value: 1 };
for (const o of [count, entries]) {
  bump(o);
  const last = held.get("last");
  last.value *= 2;
  console.log(o.value, last === o, Object.keys(last).join());
}
function always(v) {
  return typeof v === "object" && v !== null;
}
function read(c) {
  return always(c) ? c.type + String(c.value) : "no";
}
console.log(read({ type: "p", dom: null }));
