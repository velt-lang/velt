// The Node twin of tests/golden/lang/moved_part_union_payload.velt (the same program without its
// types).
function mk(n) {
  return { pkg: { source: { kind: "git", url: `url ${n}` } } };
}

function fromMap(m) {
  const sel = m.get("a");
  if (sel == null) {
    return;
  }
  const pkg = sel.pkg;
  console.log(pkg.source.kind);
}

function deep(m) {
  const t = m.get("b");
  if (t == null) {
    return;
  }
  const src = t.sel.pkg.source;
  console.log(src.kind, src.kind == "git" ? src.url : src.dir);
}

function narrowed(s) {
  const sel = s;
  if (sel == null) {
    console.log("none");
    return;
  }
  const pkg = sel.pkg;
  console.log(pkg.source.kind);
}

function destructured(m) {
  const sel = m.get("a");
  if (sel == null) {
    return;
  }
  const { pkg } = sel;
  const viaChain = m.get("a")?.pkg;
  console.log(pkg.source.kind, viaChain == null ? "none" : viaChain.source.kind);
}

function member(m) {
  const h = m.get("c");
  if (h == null || h.src.kind != "git") {
    return;
  }
  const g = h.src;
  console.log(g.url, h.n);
}

async function later(m) {
  const sel = m.get("a");
  if (sel == null) {
    return;
  }
  const pkg = sel.pkg;
  await Promise.resolve(0);
  console.log(pkg.source.kind, "after await");
}

async function main() {
  const m = new Map();
  m.set("a", mk(m.size));
  fromMap(m);
  const tops = new Map();
  tops.set("b", { sel: mk(7) });
  deep(tops);
  narrowed(mk(2));
  narrowed(undefined);
  destructured(m);
  const hs = new Map();
  hs.set("c", { src: { kind: "git", url: `c ${hs.size}` }, n: 4 });
  member(hs);
  await later(m);
  console.log(m.size, tops.size, hs.size);
}

main();
