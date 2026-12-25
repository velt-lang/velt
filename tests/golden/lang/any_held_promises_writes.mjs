// check: no leaks
// Beside a promise that rejects held as `any`, a cast of an object whose promise is fulfilled
// gives that object: writes through the type are seen through the `any` and the other way round
// (#5937). `any_held_promises_same` compares the objects through their own types too.
                                           

function bump(t) {
  t.n++;
}

async function main() {
  const other = { a: Promise.reject (new Error("rej")), n: 0 };
  try {
    await (other).a;
  } catch (e) {
    console.log("caught", (e).message);
  }
  const bag = { a: Promise.resolve("fine"), n: 1 };
  const o = bag;
  o.n = 5;
  console.log(bag.n, o.n);
  bag.n = 6;
  console.log(o.n, o === (bag));
  const d = bag;
  d.n = 7;
  console.log(bag.n);
  bump(bag);
  bump(bag);
  console.log(bag.n);
  const l = [bag];
  for (const t of l) t.n = 9;
  console.log(bag.n);
  const w = { o: bag };
  (w).o.n = 8;
  console.log(bag.n);
  const m = new Map ();
  m.set(o, 1);
  console.log(m.get(bag), new Set ([bag, o]).size);
  o.a = Promise.resolve("w");
  console.log(await bag.a);
  const part = bag;
  part.n = 10;
  console.log(bag.n, o.n);
}

main();
