// `JSON.parse` into types with read-only arrays (#5527): as the whole value, in fields, nested,
// optional, in unions and records, in a recursive interface and through a type parameter; and
// written back by `JSON.stringify`.

const field = JSON.parse('{"b":["x","y"]}');
console.log("field", field.b.join(), JSON.stringify(field));

const named = JSON.parse('{"b":["x"],"n":1}');
console.log("ReadonlyArray", named.b.join(), JSON.stringify(named));

const whole = JSON.parse("[1,2,3]");
console.log("whole", whole.length, JSON.stringify(whole));

const annotated = JSON.parse("[true,false]");
console.log("annotated", annotated.join());

const nested = JSON.parse("[[1,2],[],[3]]");
console.log("nested", nested.map((x) => x.length).join(), JSON.stringify(nested));

const page = JSON.parse('{"tags":["a"],"kids":[{"tags":["b","c"],"kids":[]}]}');
console.log("recursive", page.kids[0].tags.join(), JSON.stringify(page));

for (const text of ['{"a":[1],"b":null}', '{"b":[2,3]}']) {
  const m = JSON.parse(text);
  console.log("optional", m.a?.join(), m.b?.join(), JSON.stringify(m));
}

for (const text of ['"s"', "[1,2]", '{"k":["z"]}']) {
  const u = JSON.parse(text);
  console.log("union", typeof u, Array.isArray(u), JSON.stringify(u));
}

const record = JSON.parse('{"a":[1,2],"b":[]}');
console.log("record", record["a"].join(), JSON.stringify(record));

const mixed =
  JSON.parse('{"e":["a","b"],"d":[{"x":1}],"t":["y",2]}')

   ;
console.log("elements", mixed.e.join(), mixed.d[0].x, mixed.t[1], JSON.stringify(mixed));

function parse (text) {
  return JSON.parse(text);
}

console.log("generic", parse ('{"b":["q"]}').b.join());
