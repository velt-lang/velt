type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
type N = { i: Small }; type NB = { i: Big }
const nb: NB = { i: big }; const n: N = nb; n.i.a = 9; console.log(big.a)
