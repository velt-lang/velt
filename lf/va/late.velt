type A = { a: number }
type B = { a: number; b?: number }
type C = { b: number }
const o: any = { a: 1 };
const x = o as A; const y = o as B; y.b = 5;
const z = o as C; z.b++; x.a = 7;
console.log(o.a, o.b, y.a, z.b, "b" in o, JSON.stringify(o));
const l: any = { p: { a: 3 } }; const pa = l.p as A; pa.a = 4; (l.p as B).b = 6; console.log(JSON.stringify(l))
