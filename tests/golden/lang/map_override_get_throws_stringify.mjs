class Missing extends Error {
  key;
  constructor(k) {
    super("no " + k);
    this.key = k;
  }
}

class Strict extends Map {
  get(k){
    if (!this.has(k)) {
      throw new Missing(k);
    }
    return super.get(k);
  }
}

function look(m, k) {
  return m.get(k) ?? -1;
}

const m = new Strict();
m.set("b", 2);
console.log(JSON.stringify({ v: 1, m: m }));
console.log(m);
const plain = new Map();
console.log(look(plain, "z"));
try {
  console.log(look(m, "b"));
  console.log(look(m, "q"));
} catch (e) {
  if (e instanceof Missing) {
    console.log("missing " + e.key);
  }
}
const all = [...m.entries()].map(([k, v]) => k + "=" + v);
console.log(all.join(","));
