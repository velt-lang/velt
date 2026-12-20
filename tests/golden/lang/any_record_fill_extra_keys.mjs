// Node twin of any_record_fill_extra_keys.velt: its .out is this program's output.

function pick(o, keys) {
  const r = {};
  for (const k of keys) r[k] = o[k];
  return r;
}
console.log(pick({ a: 1, b: "x" }, ["a"]));

function makeSlots(names) {
  const slots = Object.create(null);
  slots.default = () => [1];
  for (const name of names) slots[name] = () => [2];
  return slots;
}

function read(s) {
  const a = s;
  return `${a.head?.()} ${s.default?.()} ${Object.keys(a)}`;
}

function readDeclared(s) {
  return `${s.head?.()} ${s.default?.()} ${Object.keys(s)}`;
}

console.log(read(makeSlots([])));
console.log(read(makeSlots(["head"])));
console.log(read(makeSlots(["head", "foot"])));
console.log(readDeclared(makeSlots(["head"])));
