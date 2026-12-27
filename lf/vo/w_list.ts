type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const l: Small[] = []; l.push(big); l[0].a = 9; console.log(big.a)
