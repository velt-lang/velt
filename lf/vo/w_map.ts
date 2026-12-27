type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const m = new Map<string, Small>(); m.set("x", big); const q = m.get("x"); if (q) q.a = 9; console.log(big.a)
