// Node twin of any_object_extra_keys_json.velt: its .out is this program's output.

function pass(x) {
  return x;
}

const parsed = JSON.parse('{"n":4,"tags":["x","y"]}');
const g = pass({ a: parsed.n, b: parsed.tags, c: { d: 1 } });
console.log(g.a, g.b, "b" in g, g.c.d, "z" in g);
console.log(JSON.stringify(g.b), JSON.stringify(g.c), JSON.stringify(parsed));
