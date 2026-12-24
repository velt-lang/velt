// check: no leaks
// The object an `any` holds stays that object when it is cast to a type with a promise in it, in
// a program that holds a promise that rejects as `any`: a write through one is seen through the
// other, and they are `===`, one key of a `Map` and one member of a `Set` (#5937).
                                           
                                              
                                               
                                                                    

class Refused extends Error {}

async function refuse() {
  throw new Refused("no");
}

async function refuseVoid() {
  throw new Refused("void");
}

async function say(s) {
  await null;
  return s;
}

async function num(n) {
  return n;
}

async function pause() {
  await new Promise ((r) => setTimeout(r, 1));
}

function bump(t) {
  t.n++;
}

async function calm() {
  const held = { p: say("x"), n: 1 };
  const bag = held;
  const o = bag;
  o.n = 5;
  console.log(held.n, bag.n, o === held, bag === o, o === (bag));
  const d = bag;
  d.n = 6;
  bump(bag);
  console.log(bag.n, held.n);
  const plain = held;
  plain.n = 1;
  console.log(bag.n);
  const list = [held, { p: say("y"), n: 2 }];
  for (const t of list) t.n = 9;
  console.log(list[0].n, list[1].n, held.n);
  const outer = { o: held };
  (outer).o.n = 8;
  console.log(outer.o.n, held.n);
  const m = new Map ();
  m.set(o, 1);
  console.log(m.get(bag), new Set ([bag, o]).size);
  o.p = Promise.resolve("w");
  console.log(await bag.p, await held.p);
  const opt = { p: say("z"), n: 3 };
  const q = opt;
  q.n = 4;
  q.p = say("v");
  console.log(opt.n, await opt.p);
}

async function rejecting() {
  const held = { p: refuse(), n: 1 };
  const bag = held;
  const o = bag;
  o.n = 2;
  console.log(held.n);
  try {
    console.log(await o.p);
  } catch (e) {
    console.log("caught", e instanceof Refused, (e).message);
  }
  try {
    await held.p;
  } catch (e) {
    console.log("again", e instanceof Refused);
  }
  const all = await Promise.allSettled([o.p, say("s")]);
  console.log(all.map((r) => r.status));
}

async function others() {
  const bad = { done: refuseVoid(), n: 1 };
  try {
    await (bad).done;
  } catch (e) {
    console.log("caught", (e).message);
  }
  const held = { done: pause(), n: 1 };
  const bag = held;
  const v = bag;
  v.n = 7;
  await v.done;
  await pause();
  console.log(held.n, (await Promise.all([pause(), v.done])).length);
  const src = { list: Promise.all([say("a"), say("b")]), go: () => num(4) };
  const l = src;
  console.log((await l.list).join(), await l.go());
  const nums = { a: num(1), b: num(2) };
  let sum = 0;
  for (const k of Object.keys(nums)) sum += (await (nums)[k]);
  console.log(sum, await Promise.race([l.go(), num(5)]), await Promise.any([num(6)]));
  const { promise, resolve } = Promise.withResolvers ();
  resolve(3);
  console.log(await promise, await promise.then((n) => n + 1).finally(() => console.log("fin")));
}

async function main() {
  await calm();
  await rejecting();
  await others();
}

main();
