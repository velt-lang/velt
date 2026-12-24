// check: no leaks
// As any_held_promises.velt, for an interface's field, a declared type without a cast, a parameter,
// a class's field, a type written with a type parameter, and `(m as Record<string, T>)[k]` read at
// once, of promises and of functions that throw (#5937).
                
               
                       
 

const tasks = [
  { name: "a", run: Promise.resolve(1) },
  { name: "b", run: Promise.reject(new TypeError("no")) },
];

async function tasksRun() {
  for (const t of tasks) {
    try {
      console.log(t.name, await t.run);
    } catch (e) {
      console.log(t.name, (e).name);
    }
  }
  const first = tasks[1];
  const n = await first.run.catch(() => -1);
  console.log(n);
  const q = tasks[0];
  console.log(await q.run);
  const map = new Map ();
  map.set("x", tasks[1].run);
  try {
    console.log(await map.get("x"));
  } catch (e) {
    console.log((e).message);
  }
  const maybe = tasks[1].run;
  try {
    console.log(await maybe);
  } catch (e) {
    console.log((e).message);
  }
}

const bag = { r: Promise.reject(new Error("r")), m: { k: Promise.reject(new Error("mk")) } };

                                

class Kept {
  p;
  constructor(b) {
    this.p = b.r;
  }
}

const read = (o) => o.r;

function fails() {
  throw new Error("called");
}

const fns = { a: fails, b: () => "fine" };

async function others() {
  const box = bag;
  for (const get of [() => box.r, () => new Kept(bag).p, () => read(bag)]) {
    try {
      console.log(await get());
    } catch (e) {
      console.log((e).message);
    }
  }
  try {
    console.log(await (bag.m)["k"]);
  } catch (e) {
    console.log((e).message);
  }
  const gone = (bag.m).k;
  await gone.catch((e) => console.log("catch", (e).message));
  try {
    console.log((fns)["b"] ());
    console.log((fns)["a"] ());
  } catch (e) {
    console.log((e).message);
  }
}

async function main() {
  await tasksRun();
  await others();
}

main();
