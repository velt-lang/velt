// Node twin of any_object_extra_keys_async.velt: its .out is this program's output.

function show(label, g) {
  console.log(label, g.a, g.b, "b" in g, "c" in g);
}

async function later(x) {
  await Promise.resolve();
  return x;
}

function now(x) {
  return x;
}

async function main() {
  show("sync", now({ a: 1, b: 2 }));
  const r = await later({ a: 8, b: 9 });
  show("awaited", r);
  const source = await Promise.resolve({ a: 8, b: 9 });
  const w = now(source);
  w.c = 3;
  show("written", w);
  const both = await Promise.all([later({ a: 1, b: "x" }), later({ a: 2 })]);
  for (const p of both) {
    show("all", p);
  }
}

await main();
