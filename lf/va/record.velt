type Rec = Record<string, number>
type P = { a: number; b: number }
const r: Rec = { a: 1, b: 2 }; const ar: any = r;
const p = ar as P; p.a = 10; console.log(r.a, r["b"]);
const o: any = { a: 3, b: 4 }; const q = o as Rec; q.c = 5; q.a = 6;
console.log(o.a, o.c, Object.keys(o).join(), (o as P).a);
interface Ix { [k: string]: number }
const ix = o as Ix; ix.d = 1; console.log(o.d, Object.keys(q).length)
