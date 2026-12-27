class K { static n = 3; m = 1; }
const a: any = K; console.log(a.n);
interface A { a: number } interface B { a: number; n?: number }
const x: A = { a: 1 }; const y: B = x; y.n = 4; console.log(JSON.stringify(x));
type R2 = Record<string, number | string>; const r: Record<string, number> = { q: 1 }; const w: R2 = r; w["k"] = "v"; console.log(JSON.stringify(r));
