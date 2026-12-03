async function say(p) {
  try {
    return "ok " + String(await p);
  } catch (e) {
    return "rej " + e.message;
  }
}

async function bad(m) {
  throw new Error(m);
}

class Box {
  constructor(v) {
    this.v = v;
  }
}

async function arr(xs) {
  const out = [];
  for (const p of xs) out.push(await say(p));
  return out.join(" | ");
}

async function grid(xs) {
  const out = [];
  for (const row of xs) out.push(await arr(row));
  return out.join(" / ");
}

async function tup(t) {
  return [await say(t[0]), await say(t[1])].join(" | ");
}

async function inner(t) {
  return [await say(t[0][0]), await say(t[0][1]), await say(t[1])].join(" | ");
}

async function col1(rows) {
  const out = [];
  for (const r of rows) out.push(await tup(r));
  return out.join(" / ");
}

async function cols(t) {
  return [await arr(t[0]), await arr(t[1])].join(" / ");
}

async function boxes(bs) {
  const out = [];
  for (const b of bs) out.push(await say(b.v));
  return out.join(" | ");
}

async function once() {
  console.log("once arr", await arr([Promise.resolve(1), Promise.reject(new Error("a1"))]));
  console.log("once tup", await tup([Promise.resolve(1), bad("t1")]));
  console.log("once inner", await inner([[Promise.resolve(1), Promise.resolve("s")], Promise.reject(new Error("i2"))]));
  console.log("once col1", await col1([[Promise.resolve(1), Promise.resolve(2)], [Promise.resolve(3), Promise.reject(new Error("c3"))]]));
  console.log("once cols", await cols([[Promise.resolve(1)], [Promise.resolve(2), bad("s1")]]));
  console.log("once boxes", await boxes([new Box(Promise.resolve(1)), new Box(Promise.reject(new Error("b1")))]));
  console.log("once grid", await grid([[Promise.resolve(1)], [Promise.reject(new Error("g1"))]]));
}

async function every() {
  console.log("arr 0", await arr([Promise.reject(new Error("a0")), Promise.resolve(2)]));
  console.log("arr 1", await arr([Promise.resolve(1), bad("a1")]));

  console.log("grid 0", await grid([[Promise.reject(new Error("g0")), Promise.resolve(2)], [Promise.resolve(3)]]));
  console.log("grid 1", await grid([[Promise.resolve(1)], [Promise.resolve(2), bad("g1")]]));

  console.log("tup 0", await tup([Promise.reject(new Error("t0")), Promise.resolve("s")]));
  console.log("tup 1", await tup([Promise.resolve("s"), Promise.reject(new Error("t1"))]));
  console.log("tup both", await tup([Promise.reject(new Error("x")), bad("y")]));

  console.log("inner 0", await inner([[Promise.reject(new Error("i0")), Promise.resolve(2)], Promise.resolve("c")]));
  console.log("inner 1", await inner([[Promise.resolve(1), Promise.reject(new Error("i1"))], Promise.resolve("c")]));
  console.log("inner 2", await inner([[Promise.resolve(1), Promise.resolve(2)], bad("i2")]));

  console.log("col1 row 0", await col1([[Promise.reject(new Error("r0")), Promise.resolve(2)], [Promise.resolve(3), Promise.resolve(4)]]));
  console.log("col1 row 1", await col1([[Promise.resolve(1), Promise.resolve(2)], [Promise.resolve(3), Promise.reject(new Error("r1"))]]));
  console.log("col1 both", await col1([[Promise.resolve(1), bad("r2")], [Promise.reject(new Error("r3")), Promise.resolve(4)]]));

  console.log("cols 0", await cols([[Promise.reject(new Error("s0"))], [Promise.resolve("b")]]));
  console.log("cols 1", await cols([[Promise.resolve(1), Promise.resolve(2)], [Promise.reject(new Error("s1"))]]));

  console.log("boxes 0", await boxes([new Box(bad("b0")), new Box(Promise.resolve(2))]));
  console.log("boxes 1", await boxes([new Box(Promise.resolve(1)), new Box(Promise.reject(new Error("b1")))]));
}

async function main() {
  await once();
  await every();
}

main();
