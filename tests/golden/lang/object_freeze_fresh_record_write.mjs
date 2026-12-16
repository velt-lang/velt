// The Node twin of tests/golden/lang/object_freeze_fresh_record_write.velt; its .out is what
// Node 22 prints.
const IDLE = (() => {
  const cell = {
    state: "idle",
    value: null,
    match(arm) {
      return arm + ": idle";
    },
  };
  return Object.freeze(cell);
})();

function describe(x) {
  return JSON.stringify(x);
}

function asProps(src) {
  return src;
}

function merge(parts) {
  let merged = null;
  for (const p of parts) {
    if (!merged) merged = {};
    for (const k in p) {
      if (k === "class" && merged.class) {
        merged.class = merged.class + " " + p.class;
      } else {
        merged[k] = p[k];
      }
    }
  }
  return merged ?? {};
}

function fill(keys) {
  const out = {};
  for (const k of keys) {
    out[k] = k.length;
  }
  return out;
}

const cache = {};

function lower(s) {
  return (cache[s] ||= s.toLowerCase());
}

function remember(k, v) {
  cache[k] = v;
}

console.log(describe(IDLE));
console.log(IDLE.state, IDLE.value, IDLE.match("now"));
console.log(JSON.stringify(merge([{ class: "a", id: 1 }, { class: "b", title: "t" }])));
console.log(JSON.stringify(merge([])));
console.log(JSON.stringify(fill(["x", "yy"])));
console.log(JSON.stringify(asProps({ c: 4 })));
remember("k", "v");
console.log(lower("AbC"), lower("AbC"), JSON.stringify(cache));
