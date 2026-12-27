interface A { a: number; k?: string } interface B { a: number; k?: string; n?: number }
const a: A = { a: 1, k: "k" }; const b: B = a; delete b.k; b.n = 2;
console.log(JSON.stringify(a), "k" in a, "n" in a);
