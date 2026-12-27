type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
type Wrap<T> = { v: T }
function w<T>(v: T): Wrap<T> { return { v } }
const x: Wrap<Small> = w<Small>(big); x.v.a = 9; console.log(big.a)
