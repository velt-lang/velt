function main() {
  const o = { h: { isServer: true }, pz: 1 };
  const u = o;
  const c = u;
  c.h.isServer = false;
  console.log("view", o.h.isServer);

  const bag = { a: 1, b: 2 };
  console.log("entries", Object.entries(bag).length, Object.values(bag).length);
  const spread = { ...bag };
  const { a, ...rest } = bag;
  console.log("spread", Object.keys(spread).join(","), a, Object.keys(rest).join(","));

  const l = [{ x: 1, q: 2 }];
  const e = l[0];
  e.x = undefined;
  console.log("element", e.x);
}
main();
