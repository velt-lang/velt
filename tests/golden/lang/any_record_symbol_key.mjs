// Node twin of any_record_symbol_key.velt: its .out is this program's output.

const SYM = Symbol("tag");
const OTHER = Symbol("tag");

class Tagged {
  [SYM] = 1;
}

function keys(o) {
  const seen = [];
  for (const k in o) seen.push(k);
  return `${JSON.stringify(Object.keys(o))} ${JSON.stringify(seen)} ${JSON.stringify(o)}`;
}

function main() {
  const rec = { s: 1 };
  const t = rec;
  t[SYM] = 7;
  console.log(keys(t), t[SYM], SYM in t, t[OTHER], OTHER in t);
  t[SYM] += 1;
  t[OTHER] = 9;
  console.log(t[SYM], t[OTHER], rec[SYM]);
  rec[OTHER] = 10;
  console.log(t[OTHER]);
  console.log(delete t[SYM], t[SYM], SYM in t, keys(t));
  const u = rec;
  console.log(u[OTHER]);

  const c = new Tagged();
  c[SYM] = 5;
  console.log(c[SYM], SYM in c, keys(c));

  const v = SYM;
  console.log(typeof v, v === SYM, v === OTHER, String(v));
  const m = new Map();
  m.set(SYM, 3);
  m.set(OTHER, 4);
  const ma = m;
  console.log(m.get(SYM), ma.get(OTHER), m.size);
  const holder = { k: 1 };
  console.log(JSON.stringify(holder));
}
main();
