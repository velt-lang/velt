// Node twin of inspect_layout_reuse.velt (#3986): prints inspect_layout_reuse.out.
class Point {
  constructor(x, y, label) {
    this.x = x;
    this.y = y;
    this.label = label;
  }
}
class Ring {
  name;
  next = null;
  constructor(n) {
    this.name = n;
  }
}

function main() {
  const columns = [];
  for (let i = 0; i < 40; i++) {
    columns.push(i * 7);
  }
  const large = [];
  for (let i = 0; i < 3000; i++) {
    large.push(i);
  }
  const words = [];
  for (let i = 0; i < 30; i++) {
    words.push("w" + i);
  }
  const m = new Map();
  for (let i = 0; i < 8; i++) {
    m.set("key" + i, i);
  }
  const s = new Set(["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"]);
  const ring = new Ring("a");
  ring.next = ring;
  const p = new Point(1, 2, "a label that is fairly long, and then some more text");
  const wide = { name: "日本語のテキストとても長い名前です", emoji: "😀😀😀😀😀😀😀😀", more: "éééééééééééééé" };
  const nested = { a: { b: { c: [1, 2, 3], d: "dddddddddddddddddddddddddddddd" }, e: "eeeeeeeeeeeeeeeeeeee" } };
  const split = { text: "a line of the text\n".repeat(5), after: "y" };
  for (let round = 0; round < 2; round++) {
    console.log(wide);
    console.log(p);
    console.log(split);
    console.log({ short: [1, 2, 3], text: "y".repeat(60) });
    console.log(columns);
    console.log(nested);
    console.log(large.length, large);
    console.log({ a: 1 }, [1, 2, 3, 4, 5, 6, 7, 8]);
    console.log(words);
    console.log(m);
    console.log(s);
    console.log(ring);
    console.log("%s and %s", p, { alpha: "aaaaaaaaaaaaaaaaaaaa", beta: "bbbbbbbbbbbbbbbbbbbb", n: [1] });
  }
}

async function task(id, n) {
  for (let i = 0; i < n; i++) {
    await Promise.resolve(0);
    const v = [];
    for (let j = 0; j < 7 + id; j++) {
      v.push(j * id);
    }
    console.log(id, { id: id, label: "task " + id + " step " + i + " with a long enough label", v: v });
  }
}

main();
await task(1, 2);
await task(2, 2);
console.log({ last: "after the tasks", wide: "ü".repeat(70) });
