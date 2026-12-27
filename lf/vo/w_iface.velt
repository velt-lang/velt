type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
interface I { a: number; go(): number }
type L = { a: number; b: string; go: () => number }
const l: L = { a: 1, b: "", go: () => 2 }; const i: I = l; i.a = 9; console.log(l.a, i.go())
