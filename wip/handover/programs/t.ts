class Item { k: number; name: string; constructor(k: number, name: string) { this.k = k; this.name = name; } }
let calls = 0;
let stop = -1;
function tick(): void { calls++; if (calls === stop) { throw new Error(`at ${calls}`); } }
function num(i: number): number { return (i * 7919) % 1009; }
function check<T>(what: string, make: () => T[], show: (x: T) => string, sort: (xs: T[]) => void): void {
  calls = 0; stop = -1;
  const plain = make(); sort(plain);
  const total = calls;
  let sum = 0;
  for (let i = 1; i < plain.length; i++) { if (show(plain[i]) === show(plain[i - 1])) sum++; }
  const before = make().map(show).join();
  for (const at of [1, 2, Math.floor(total / 2), total - 1, total]) {
    if (at < 1) continue;
    const xs = make(); calls = 0; stop = at;
    let got = "none";
    try { sort(xs); } catch (e) { got = (e as Error).message; }
    const same = xs.map(show).join() === before;
    if (!same || got !== `at ${at}`) console.log("BAD", what, xs.length, at, got, same, xs.length);
  }
  stop = -1;
  console.log(what, plain.length, sum, plain.slice(0, 4).map(show).join());
}
for (const n of [2, 3, 5, 12, 13, 14, 20, 21, 100, 5000]) {
  const ids: number[] = []; for (let i = 0; i < n; i++) ids.push(num(i));
  check("string", () => ids.map((i) => `s${i}`), (x) => x, (xs) => { xs.sort((a, b) => { tick(); return a < b ? -1 : a > b ? 1 : 0; }); });
  check("number", () => ids.slice(), (x) => String(x), (xs) => { xs.sort((a, b) => { tick(); return a - b; }); });
  check("object", () => ids.map((i) => new Item(i, `n${i}`)), (x) => x.name, (xs) => { xs.sort((a, b) => { tick(); return b.k - a.k; }); });
  check("maybe", () => ids.map((i): string | undefined => (i % 5 === 0 ? undefined : `s${i}`)), (x) => x ?? "-", (xs) => { xs.sort((a, b) => { tick(); return a! < b! ? -1 : 1; }); });
  check("up", () => { const s = ids.map((i) => `s${i}`); s.sort(); s.push("a"); return s; }, (x) => x, (xs) => { xs.sort((a, b) => { tick(); return a < b ? -1 : a > b ? 1 : 0; }); });
  const f = new Float64Array(ids);
  calls = 0; stop = 2; let r = "none";
  try { f.sort((a, b) => { tick(); return a - b; }); } catch (e) { r = (e as Error).message; }
  console.log("f64", f.join() === ids.join(), r);
}
