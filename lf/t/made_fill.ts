interface Shape { kind: string } interface Round extends Shape { r: number }
function isRound(s: Shape): s is Round { return "r" in s; }
const s: Shape = { kind: "sq" };
console.log(isRound(s));
function make(): Round { return { kind: "c", r: 2 }; }
const t: Shape = make(); if ("r" in t) console.log((t as Round).r);
interface A { a: number } interface B { a: number; n?: number }
const a: A = { a: 1 }; const b: B = a; b.n = 3; console.log(JSON.stringify(a));
