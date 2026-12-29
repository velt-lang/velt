// Node twin of proxy_union_tag_asked.velt: prints its .out.

let refuses = false;
let reads = 0;
const guard = {
  get(o, k) {
    reads++;
    if (refuses) throw new RangeError("no " + String(k));
    return o[k];
  },
};
const behind = (n) => new Proxy({ kind: "on", n, v: n }, guard);
class Teller {
  told(s) {
    return s.kind === "on" ? "on" : "off";
  }
  chosen(s) {
    switch (s.kind) {
      case "on":
        return "on";
      case "off":
        return "off " + s.n;
    }
    return "none";
  }
  either(s) {
    return s.kind === "on" ? "on" : "off";
  }
  orNull(s) {
    return s === null ? "null" : s.kind === "off" ? "off" : "on";
  }
  orNumber(s) {
    return typeof s === "number" ? "number" : s.kind === "off" ? "off" : "on";
  }
  got(s) {
    return s.kind === "on" ? `on ${s.v}` : `off ${s.v}`;
  }
}
const t = new Teller();
function each(name, write) {
  const b = behind(1);
  const s = b;
  const before = t.told(s);
  write(b);
  reads = 0;
  const after = t.told(s);
  console.log(name, before, after, reads);
  refuses = true;
  try {
    console.log(t.told(s));
  } catch (e) {
    console.log(name, "caught", e.message);
  }
  refuses = false;
}
const key = "ki" + "nd";
each("name", (o) => {
  o.kind = "off";
});
each("key", (o) => {
  o[key] = "off";
});
each("Reflect.set", (o) => {
  Reflect.set(o, "kind", "off");
});
each("copied", (o) => {
  const from = { kind: "off", n: 2 };
  for (const k in from) o[k] = from[k];
});
each("as another type", (o) => {
  o.kind = "off";
});
each("not written", () => {});
function forms(b) {
  const all = [t.chosen(b), t.either(b), t.orNull(b)];
  return [...all, t.orNumber(b), t.got(b)].join(", ");
}
const b = behind(3);
console.log(forms(b));
const [s, e, m, x, g] = [b, b, b, b, b];
b.kind = "off";
console.log(t.chosen(s), t.either(e), t.orNull(m), t.orNumber(x), t.got(g));
console.log(forms(b));
b.kind = "neither";
console.log(t.told(s), t.chosen(s));
refuses = true;
for (const f of [() => t.chosen(s), () => t.either(e), () => t.orNull(m), () => t.orNumber(x), () => t.got(g)]) {
  try {
    console.log(f());
  } catch (e) {
    console.log(e.name, e.message);
  }
}
