type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const cb = (k: (s: Small) => void): void => k(big); cb((s) => { s.a = 9 }); console.log(big.a)
