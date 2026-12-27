type R1 = Record<string, number>;
type R2 = Record<string, number | string>;
function put(r: R2): void { r["z"] = "s"; }
const r: R1 = { x: 1 };
put(r);
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3;
console.log(JSON.stringify(r), JSON.stringify(a), a === b);
