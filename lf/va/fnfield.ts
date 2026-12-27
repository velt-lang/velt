interface Op { run: (n: number) => number }
interface Om { run(n: number): number }
class M { k = 2; run(n: number): number { return n * this.k } }
class F { run: (n: number) => number; constructor(k: number) { this.run = (n) => n + k } }
const l: any[] = [new M(), new F(3), { run: (n: number) => n - 1 }, { run(n: number) { return n * 10 } }];
for (const a of l) { const o = a as Op; const m = a as Om; console.log(m.run(5), o === a, m === a, typeof o.run) }
const f = l[1] as Op; f.run = (n) => n * 100; console.log((l[1] as Om).run(2), l[1].run(3))
