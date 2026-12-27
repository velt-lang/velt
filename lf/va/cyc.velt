type N = { next?: N; v: number }
const a: any = { v: 1 }; const b: any = { v: 2, x: 1 }; const n = a as N; n.next = b as N; b.next = a;
n.next.v = 20; let s = 0; let c: N | undefined = n; for (let i = 0; i < 4 && c; i++) { s += c.v; c = c.next }
console.log(s, b.v, a.next === b, a.next.next.v)
