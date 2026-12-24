// Node twin of predicate_object_through_any.velt.
function cell(value) {
  return { isCell: true, value };
}
function isCell(v) {
  return v !== null && typeof v === "object" && "isCell" in v;
}
function show(c) {
  if (c == null || typeof c === "boolean") return "nothing";
  if (isCell(c)) return "cell of " + show(c.value);
  if (typeof c === "string" || typeof c === "number") return "text " + c;
  if (Array.isArray(c)) return "[" + c.map(show).join("; ") + "]";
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
