type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
class H { s: Small; constructor(x: Small) { this.s = x } put(): void { this.s.a = 9 } }
new H(big).put(); console.log(big.a)
