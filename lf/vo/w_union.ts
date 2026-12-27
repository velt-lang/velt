type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const u: Small | string = big; if (typeof u !== "string") u.a = 9; console.log(big.a)
