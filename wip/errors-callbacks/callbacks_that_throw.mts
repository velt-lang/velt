// Every function of the standard library that calls one of the program's: thrown out of at the first
// call, one in the middle and the last, the array, map or set it went over is as it was, and what was
// made on the way is let go once.
class Box {
  readonly name: string;
  constructor(name: string) {
    this.name = name;
  }
}

const calls = { left: 0, made: 0 };

function tick(): void {
  if (calls.left === 0) {
    calls.left = -1;
    throw new Error("stop " + calls.made);
  }
  calls.left -= 1;
  calls.made += 1;
}

function* given<T>(xs: T[]): Generator<T> {
  for (const x of xs) {
    tick();
    yield x;
  }
}

function digest(texts: string[]): string {
  let h = 7;
  for (const t of texts) {
    for (let i = 0; i < t.length; i++) {
      h = (h * 31 + t.charCodeAt(i)) % 1000003;
    }
    h = (h * 31 + 1) % 1000003;
  }
  return `${texts.length}:${h}`;
}

function every<T>(kind: string, make: (i: number) => T, show: (x: T) => string): void {
  const all = (xs: T[]): string => digest(xs.map(show));
  const by = (a: T, b: T): number => {
    const x = show(a);
    const y = show(b);
    return x < y ? -1 : x > y ? 1 : 0;
  };
  const ops: [string, (xs: T[]) => string][] = [
    ["map", (xs) => all(xs.map((x) => (tick(), x)))],
    ["map to text", (xs) => digest(xs.map((x) => (tick(), show(x) + "!")))],
    ["filter", (xs) => all(xs.filter((x) => (tick(), show(x).length > 2)))],
    ["forEach", (xs) => (xs.forEach(() => tick()), all(xs))],
    ["some", (xs) => `${xs.some(() => (tick(), false))}`],
    ["every", (xs) => `${xs.every(() => (tick(), true))}`],
    ["find", (xs) => `${xs.find(() => (tick(), false)) === undefined}`],
    ["findIndex", (xs) => `${xs.findIndex(() => (tick(), false))}`],
    ["findLast", (xs) => `${xs.findLast(() => (tick(), false)) === undefined}`],
    ["findLastIndex", (xs) => `${xs.findLastIndex(() => (tick(), false))}`],
    ["reduce", (xs) => xs.reduce((s, x) => (tick(), s + show(x)), "")],
    ["reduceRight", (xs) => xs.reduceRight((s, x) => (tick(), s + show(x)), "")],
    ["flatMap", (xs) => all(xs.flatMap((x) => (tick(), [x, x])))],
    ["sort", (xs) => all(xs.sort((a, b) => (tick(), by(a, b))))],
    ["toSorted", (xs) => all(xs.toSorted((a, b) => (tick(), by(a, b))))],
    ["Array.from", (xs) => all(Array.from(xs, (x) => (tick(), x)))],
    ["Array.from length", (xs) => all(Array.from({ length: xs.length }, (_, i) => (tick(), make(i))))],
    ["spread", (xs) => all([...given(xs)])],
    ["push spread", (xs) => (xs.push(...given(xs.slice())), all(xs))],
    ["splice spread", (xs) => (xs.splice(1, 1, ...given(xs.slice())), all(xs))],
    ["Array.from iterator", (xs) => all(Array.from(given(xs)))],
    ["new Set", (xs) => `${new Set(given(xs)).size}`],
    ["Set.forEach", (xs) => { const s = new Set(xs); s.forEach(() => tick()); return `${s.size}`; }],
    ["new Map", (xs) => `${new Map(given(xs.map((x): [string, T] => [show(x), x]))).size}`],
    ["Map.forEach", (xs) => {
      const m = new Map(xs.map((x): [string, T] => [show(x), x]));
      m.forEach(() => tick());
      return `${m.size}`;
    }],
    ["fromEntries", (xs) => digest(Object.keys(Object.fromEntries(given(xs.map((x): [string, T] => [show(x), x])))))],
    ["Map.groupBy", (xs) => `${Map.groupBy(xs, (x) => (tick(), show(x).length)).size}`],
    ["Object.groupBy", (xs) => digest(Object.keys(Object.groupBy(xs, (x) => (tick(), `k${show(x).length}`))))],
    ["filter that writes", (xs) => all(xs.filter((_, i) => { if (i % 3 === 0) { xs.push(make(i)); } tick(); return true; }))],
    ["forEach that empties", (xs) => { let n = 0; xs.forEach(() => { xs.pop(); n += 1; tick(); }); return `${n}`; }],
  ];
  for (const [name, op] of ops) {
    for (const size of [3, 40]) {
      for (const at of [0, 1, size - 1, 100000]) {
        const xs: T[] = [];
        for (let i = 0; i < size; i++) {
          xs.push(make((i * 7) % size));
        }
        calls.left = at;
        calls.made = 0;
        let end: string;
        try {
          end = op(xs);
        } catch (e) {
          end = e instanceof Error ? e.message : "no error";
        }
        console.log(kind, name, size, at, end.length > 60 ? digest([end]) : end, all(xs));
      }
    }
  }
}

every<string>("text", (i) => `t${i}-${i * i}`, (x) => x);
every<Box>("object", (i) => new Box(`b${i}-${i * i}`), (x) => x.name);
every<number>("number", (i) => i * 1.5, (x) => `n${x}`);
every<string | undefined>("maybe", (i) => (i % 4 === 3 ? undefined : `m${i}`), (x) => x ?? "none");
every<[string, Box]>("pair", (i) => [`p${i}`, new Box(`q${i}`)], (x) => x[0] + x[1].name);

// The same for what goes over texts and values: a replacer, a reviver, a `toJSON`.
class Loud {
  readonly n: number;
  constructor(n: number) {
    this.n = n;
  }
  toJSON(): string {
    tick();
    return `loud ${this.n}`;
  }
}
const text = "a1 b2 c3 a4 b5";
const rows = [1, 2, 3].map((n) => ({ n, name: `row ${n}` }));
const others: [string, () => string][] = [
  ["replace", () => text.replace(/[a-c]/g, (m) => (tick(), m + m))],
  ["replaceAll", () => text.replaceAll("a", (m) => (tick(), m + m))],
  ["stringify", () => JSON.stringify(rows, (_, v) => (tick(), v))],
  ["toJSON", () => JSON.stringify([new Loud(1), new Loud(2), new Loud(3)])],
  ["parse", () => `${JSON.stringify(JSON.parse('[1,{"a":"b"},[2,"c"]]', (_, v) => (tick(), v)))}`],
];
for (const [name, op] of others) {
  for (const at of [0, 1, 2, 100000]) {
    calls.left = at;
    calls.made = 0;
    try {
      console.log(name, at, op());
    } catch (e) {
      console.log(name, at, e instanceof Error ? e.message : "no error");
    }
  }
}
