type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const l: Small[] = [big].map((x): Small => x); l.forEach((s) => { s.a = 9 }); console.log(big.a)
