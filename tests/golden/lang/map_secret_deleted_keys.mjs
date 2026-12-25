// A map whose keys pile up places them by a secret. Its deleted entries have no key any more, and
// neither a walk nor the look at its newest keys reads one (#5942).

// Multiples of a large Fibonacci number: the hash puts them all next to each other.
const STEP = 1548008755920;

const boxes = [];

function keyOf(i) {
  if (i < 600 || i % 4 === 0) {
    return i * STEP;
  }
  if (i % 4 === 1) {
    return `key ${i}, longer than a word`;
  }
  if (i % 4 === 2) {
    return i % 8 === 2;
  }
  while (boxes.length <= i) {
    boxes.push({ id: boxes.length });
  }
  return boxes[i];
}

function nullValues() {
  const m = new Map();
  for (let i = 0; i < 900; i++) {
    m.set(keyOf(i), i % 5 === 0 ? i : null);
  }
  const all = m.size;
  let gone = 0;
  for (let i = 0; i < 898; i += 3) {
    gone += m.delete(keyOf(i)) ? 1 : 0;
  }
  let loop = 0;
  let nulls = 0;
  for (const [k, v] of m) {
    loop += m.has(k) ? 1 : 0;
    nulls += v === null ? 1 : 0;
  }
  let each = 0;
  m.forEach((_, k) => {
    each += m.has(k) ? 1 : 0;
  });
  let iterated = 0;
  for (const k of m.keys()) {
    iterated += m.has(k) ? 1 : 0;
  }
  console.log("null values:", all, gone, m.size, loop, nulls, each, iterated);
  console.log([...m.entries()].length, new Map(m).size, m.has(keyOf(3)), m.has(keyOf(4)));
  // Deletes while a walk is at the entry, and at later ones.
  let left = 0;
  let n = 0;
  for (const k of m.keys()) {
    n++;
    if (n % 2 === 0) {
      m.delete(k);
      m.delete(keyOf(n * 3 + 1));
    } else {
      left++;
    }
  }
  let seen = 0;
  m.forEach(() => {
    seen++;
  });
  console.log("deleted on the way:", n, left, seen === m.size);
}

function newestDeleted() {
  const m = new Map();
  for (let i = 0; i < 2000; i++) {
    m.set(i * STEP, i);
  }
  // Each new key goes once the next one is there: nearly all of the newest are deleted entries,
  // while the map looks at them, grows and compacts.
  for (let i = 2000; i < 9000; i++) {
    m.set(`key ${i}, longer than a word`, i);
    m.set({ id: i }, i);
    m.set(i * STEP, i);
    m.delete(`key ${i}, longer than a word`);
    if (i % 3 !== 0) {
      m.delete(i * STEP);
    }
  }
  let found = 0;
  for (let i = 0; i < 9000; i++) {
    found += m.get(i * STEP) === i ? 1 : 0;
  }
  let sum = 0;
  for (const [k, v] of m) {
    sum += v;
  }
  console.log("newest deleted:", m.size, found, sum, m.has("key 2000, longer than a word"));
}

nullValues();
newestDeleted();
