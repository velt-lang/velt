// Node twin of any_symbol_share_heap.velt: the same program with its types removed.



const Fragment = Symbol.for("velt.fragment");
const Text = Symbol("text");

function isFragment(v) {
  return v.type === Fragment;
}

function kindOf(w) {
  return typeof w.kind;
}

function main() {
  const a = { type: Fragment, label: "a" };
  const b = { type: Text, label: "b" };
  const w = { kind: Text };
  let fragments = 0;
  let texts = 0;
  let symbols = 0;
  for (let i = 0; i < 1000; i++) {
    const p = a;
    const q = i % 2 == 0 ? a : b;
    if (isFragment(p)) {
      fragments++;
    }
    if (q.type === Text) {
      texts++;
    }
    const x = w;
    if (kindOf(x) === "symbol") {
      symbols++;
    }
  }
  console.log(fragments, texts, symbols);
  const c = a;
  console.log(c.type === a.type, c.type === Fragment, b.type === Text, b.type === Fragment);
  console.log(String(c.type), String(b.type), typeof c.type);
  const keys = new Map();
  keys.set(Fragment, 1);
  const t = c.type;
  console.log(keys.get(t), t.description);
  const list = [];
  for (let i = 0; i < 5; i++) {
    list.push(i % 2 == 0 ? a : b);
  }
  console.log(list.filter((v) => v.type === Fragment).length);
}

main();
