// The same as `moved_before_a_throw` where the later part is an `await` that rejects (#5762).
const long = (s) => "long text on the heap for " + s;
const fails = async (s) => {
  await Promise.resolve();
  throw new Error(s);
};
const message = (e) => e.message;
const join = (a, b) => a + b;

class Pair {
  constructor(a, b) {
    this.a = a;
    this.b = b;
  }
}

async function literals() {
  let b = long("array");
  try {
    const xs = [b, await fails("1")];
    b = "new";
    console.log(xs);
  } catch (e) {
    console.log(message(e), b);
  }
  try {
    const o = { p: b, q: { r: await fails("2") } };
    b = "new";
    console.log(o);
  } catch (e) {
    console.log(message(e), b);
  }
  try {
    const s = `${b}, ${await fails("3")}`;
    b = "new";
    console.log(s);
  } catch (e) {
    console.log(message(e), b);
  }
}

async function calls() {
  let b = long("call");
  try {
    const s = join(b, await fails("4"));
    b = "new";
    console.log(s);
  } catch (e) {
    console.log(message(e), b);
  }
  try {
    const p = new Pair(b, await fails("5"));
    b = "new";
    console.log(p.a);
  } catch (e) {
    console.log(message(e), b);
  }
}

async function returned() {
  const b = long("return");
  try {
    return [b, await fails("6")];
  } catch (e) {
    return [message(e), b];
  } finally {
    console.log("finally", b);
  }
}

// The promise itself is put into the array.
async function promises() {
  const p = Promise.resolve(long("promise"));
  try {
    const xs = [p, Promise.resolve(await fails("7"))];
    console.log(xs.length);
  } catch (e) {
    console.log(message(e), await p);
  }
}

async function* yielded() {
  let b = long("yield");
  try {
    yield [b, await fails("8")];
    b = "new";
  } catch (e) {
    yield [message(e), b];
  }
}

await literals();
await calls();
console.log(await returned());
await promises();
for await (const x of yielded()) console.log(x);

let top = long("module");
try {
  const xs = { a: top, b: await fails("9") };
  top = "new";
  console.log(xs);
} catch (e) {
  console.log(message(e), top);
}
