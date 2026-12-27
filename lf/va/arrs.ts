type P = { x: number; y?: number }
const l: any = [{ x: 1 }, { x: 2, y: 3 }, new (class Q { x = 9; q(): number { return this.x } })()];
const t = l as P[]; for (const p of t) { p.x++; } t[0].y = 5;
console.log(l.map((e: any) => e.x).join(), l[0].y, l[2].q());
const [f, ...r] = l as any[]; (r[0] as P).x = 100; (f as P).x = 50; console.log(t[1].x, t[0].x)
