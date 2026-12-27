type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
function g(): Small { return big }
g().a = 9; console.log(big.a)
