type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
function set<T extends Small>(x: T): void { x.a = 9 }
set(big); console.log(big.a)
