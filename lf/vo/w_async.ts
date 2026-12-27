type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
const p = (async (): Promise<Small> => big)(); p.then((s) => { s.a = 9; console.log(big.a) })
