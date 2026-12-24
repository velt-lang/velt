// The Node twin of object_view_adds_field_proxy.velt.
function make(name) {
  return {
    name,
    run() {
      return 1;
    },
  };
}
function item(name) {
  return { name, run: () => 2 };
}
function provide(ctx, key, value) {
  const node = ctx;
  (node.provides ??= new Map()).set(key, value);
}
function inject(ctx, key) {
  return ctx.provides?.get(key) ?? -1;
}

function main() {
  const a = make("a");
  const b = item("b");
  const c = make("c");
  provide(a, "x", 1);
  provide(a, "y", 2);
  console.log(inject(a, "x"), inject(a, "y"), inject(c, "x"), a.run());

  const t = b;
  t.name = "d";
  t.tag = "new";
  t.count = 1;
  t.count = (t.count ?? 0) + 2;
  console.log(b.name, t.tag, t.count, b.run());

  console.log(Object.keysb.join(), "tag" in b, "provides" in b, "provides" in a);
  const listed = [];
  for (const k in b) listed.push(k);
  console.log(listed.join(), JSON.stringify(t));
  console.log(Object.keys({ ...b }).join());
  console.log(b.tag, b["count"]);

  delete t.tag;
  console.log(t.tag, "tag" in b, Object.keysb.join());
  t.tag = "again";
  console.log(Object.keysb.join(), t.tag);
  t.tag = undefined;
  console.log(t.tag, "tag" in b);

  const all = [item("e"), b];
  const by = new Map([[all[0], "first"]]);
  provide(all[1], "z", 9);
  console.log(inject(b, "z"), by.get(all[0]), all[1] === b);
}
main();

const made= new Proxy({}, {});
console.log(typeof made);
