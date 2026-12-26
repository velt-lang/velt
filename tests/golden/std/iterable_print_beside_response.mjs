// An iterable value prints as the object it is in a program that loads fetch's classes, whose
// readers of a body hold a lock.
class RangeUp {
  constructor(n) { this.n = n; }
  *[Symbol.iterator]() {
    for (let i = 0; i < this.n; i++) {
      yield i;
    }
  }
}

function* some() {
  yield 1;
}

async function* later() {
  yield 1;
}

function* failing(n) {
  if (n > 1) {
    throw new RangeError("too many");
  }
  yield n;
}

async function* failingLater(n) {
  if (n > 1) {
    throw new RangeError("too many");
  }
  yield n;
}

async function main() {
  const r = new Response("body");
  console.log(r.status, await r.text());

  const held = later();
  console.log(held);
  console.log({ held }, [held]);
  const any = held;
  console.log(any);

  const sync = some();
  console.log(sync);
  console.log({ sync }, [sync]);
  const anySync = sync;
  console.log(anySync);
  const list = [1, 2];
  console.log(list, { list });

  // Ones that may throw, where the type written names no error.
  const f = failing(1);
  const g = failingLater(1);
  console.log(f, { g }, [g]);
  const each = [later(), failingLater(2)];
  console.log(each);

  const it = some();
  console.log(it);
  const own = new RangeUp(2);
  console.log(own, [...own]);
  for await (const x of held) {
    console.log(x);
  }
}

main();
