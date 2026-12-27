type S = { k: "s"; n: number }
type T = { k: "t"; s: string; n?: number }
type U = S | T
const l: any[] = [{ k: "s", n: 1 }, { k: "t", s: "x" }];
for (const a of l) { const u = a as U; if (u.k === "s") u.n++; else { u.s += "y"; u.n = 3 } console.log(JSON.stringify(a)) }
