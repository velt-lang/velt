type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
type S2 = { b: string }
const s: Small = big; const s2: S2 = big; s2.b = "q"; console.log(big.b, s.a)
