// The Node twin of tests/golden/std/json_replacer_ancestors_classes.velt (the same program
// without its types).
class P {
  name;
  n = 1;
  constructor(n) {
    this.name = n;
  }
}

class MapHolder {
  name = "mh";
  m = new Map();
}

class Holder {
  label = "h";
  p = new P("q");
}

function attempt(what, f) {
  const seen = [];
  try {
    console.log(what, f(seen), seen.join());
  } catch (e) {
    console.log(what, e.name, seen.join());
  }
}

const p = new P("p");
attempt("plain", (seen) =>
  JSON.stringify(p, (k, v) => {
    seen.push(k);
    return k === "name" ? { up: p } : v;
  }),
);
const mh = new MapHolder();
attempt("map", (seen) =>
  JSON.stringify(mh, (k, v) => {
    seen.push(k);
    return k === "m" ? { up: mh } : v;
  }),
);
attempt("array", (seen) =>
  JSON.stringify(mh, (k, v) => {
    seen.push(k);
    return k === "name" ? [mh] : v;
  }),
);
const h = new Holder();
attempt("holder", (seen) =>
  JSON.stringify(h, (k, v) => {
    seen.push(k);
    return k === "n" ? { back: h } : v;
  }),
);
attempt("held", (seen) =>
  JSON.stringify(h, (k, v) => {
    seen.push(k);
    return k === "n" ? { back: h.p } : v;
  }),
);
attempt("other", (seen) =>
  JSON.stringify(h, (k, v) => {
    seen.push(k);
    return k === "n" ? { back: p } : v;
  }),
);
attempt("no cycle", (seen) =>
  JSON.stringify(h, (k, v) => {
    seen.push(k);
    return k === "n" ? { copy: "p" } : v;
  }),
);
