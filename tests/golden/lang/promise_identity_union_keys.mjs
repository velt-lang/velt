// Promises beside strings as the keys of a `Set` and a `Map` given to a spawned task: moved there,
// they hash their keys again (#508) and find each of them, as Node does (promise_identity_tasks has
// promises alone). Node twin: promise_identity_union_keys.mjs.

// A task is a call here: nothing is moved.
const spawn = (x) => x;

async function f(n        )                  {
  await Promise.resolve();
  return n;
}

async function check(s          )                  {
  let found = 0;
  let sum = 0;
  for (const x of s) {
    if (s.has(x)) {
      found++;
    }
    sum += typeof x === "string" ? x.length : await x;
  }
  return `${s.size} found ${found} sum ${sum}`;
}

// Null values and deleted entries: which entries are live is asked of the index.
async function walk(m                         )                  {
  let seen = 0;
  let found = 0;
  m.forEach((_, k) => {
    seen++;
    if (m.has(k)) {
      found++;
    }
  });
  let deleted = 0;
  for (const k of [...m.keys()]) {
    if (m.delete(k)) {
      deleted++;
    }
  }
  return `seen ${seen} found ${found} deleted ${deleted} left ${m.size}`;
}

async function main() {
  const s = new Set     ();
  for (let i = 0; i < 40; i++) {
    s.add(i % 2 === 0 ? f(i) : `a longer key, on the heap ${i}`);
  }
  console.log(await spawn(check(s)));

  const m = new Map                    ();
  for (let i = 0; i < 40; i++) {
    m.set(i % 2 === 0 ? f(i) : `key ${i}`, i % 3 === 0 ? null : i);
  }
  m.delete("key 1");
  m.delete("key 3");
  console.log(await spawn(walk(m)));
}

main();
