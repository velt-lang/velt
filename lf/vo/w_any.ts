type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const an: any = big; const s: Small = an; s.a = 9; console.log(big.a)
