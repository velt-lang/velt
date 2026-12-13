function signal(target) {
  if (typeof target !== "object" || target === null) {
    return { value: target };
  }
  const o = target;
  o.$set = (v) => {
    for (const k in v) o[k] = v[k];
  };
  return o;
}

function untracked(fn) {
  return fn();
}

const props = { a: 1, b: "x" };
const sp = untracked(() => signal(props));
sp.c = 3;
sp.$set({ a: 2, b: "y", c: 4 });
console.log(sp.a, sp.b, sp.c);
console.log(Object.keys(sp).filter((k) => k !== "$set").join(","));
console.log(props.a, props.c);
console.log(signal(5).value);

function tagged(v, tag) {
  const o = v;
  o.tag = tag;
  return o;
}
const bag = { n: 1 };
const t = tagged(bag, "bag");
console.log(t.tag, t.n, Object.keys(t).join(","));
