type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }
class H<T extends Small> { constructor(public s: T) {} put(): void { this.s.a = 9 } }
const h: H<Small> = new H<Small>(big); h.put(); console.log(big.a)
