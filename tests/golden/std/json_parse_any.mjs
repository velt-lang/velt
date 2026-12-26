// Node twin of json_parse_any.velt.
const show = (text2) => {
  const v = JSON.parse(text2);
  console.log(v, typeof v, Array.isArray(v), JSON.stringify(v));
};
for (const text2 of [
  "1",
  '"a"',
  "null",
  "true",
  "[]",
  "{}",
  " [1 , 2 ] ",
  "-0",
  "1e3",
  '"\\u00e9"'
]) {
  show(text2);
}
show('{"a":{"b":[{"c":null}]},"2":"b","1":"a"}');
for (const text2 of ["", "{", "[1,]", '{"a":1,}', "nul", "01", '"x', "1 2", '{"a" 1}']) {
  try {
    show(text2);
  } catch (e) {
    console.log(e instanceof SyntaxError);
  }
}
const o = JSON.parse('{"x":1,"__proto__":{"y":1},"x":3,"constructor":4,"":5,"list":[1]}');
console.log(Object.keys(o).join("|"), o.x, o[""], "x" in o, "z" in o, o.nope === void 0);
o.list.push("two");
delete o.x;
o.more = { n: 1 };
console.log(JSON.stringify(o.list), o.x === void 0, o.more.n + 1);
const table = JSON.parse("[[1,2],[3,[4]],{}]");
table[0].push(9);
console.log(table[0].length, table[1][1][0], table.length, [...table[0]]);
const n = JSON.parse('{"id":7}');
const u = JSON.parse("[1,2]");
if (Array.isArray(u)) {
  console.log(n.id, u.length);
}
const load = (text2) => JSON.parse(text2);
const loaded = load('{"ok":true}');
if (typeof loaded === "object" && loaded !== null) {
  console.log(loaded.ok);
}
const inner = JSON.parse('{"a":{"n":4}}').a;
const { a, ...rest } = JSON.parse('{"a":1,"b":2,"c":3}');
console.log(inner.n + 1, a, rest);
const text = '{"type":"t","payload":{"a":[1,{"b":2}]},"tags":[1,"x",null],"extra":{"k":[1]},"meta":null}';
const m = JSON.parse(text);
console.log(m.payload, m.tags, m.extra, m.meta, m.opt === void 0, m.gone === void 0);
console.log(JSON.stringify(m) === text);
const list = JSON.parse('[{"v":1},{"v":[2]}]');
console.log(list.map((x) => x.v));
const map = new Map(
  Object.entries(JSON.parse('{"q":1}'))
);
console.log(map);
let deep = JSON.parse("[".repeat(100) + "]".repeat(100));
let levels = 0;
while (deep.length > 0) {
  deep = deep[0];
  levels++;
}
console.log(levels);
