type T = { t: "a"; v: number } | { t: "b"; w?: string };
function mk(n: number) { return n ? { t: "a" as const, v: 1 } : { t: "b" as const, w: "x" }; }
const x: T = mk(1); if (x.t === "a") x.v = 5; console.log(JSON.stringify(x));
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3; delete b.n; console.log(JSON.stringify(a));
