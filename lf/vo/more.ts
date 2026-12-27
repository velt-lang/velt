type Small = { a: number }
type Mid = { a: number; b?: string }
type Big = { a: number; b: string; c: { d: number; e?: number } }
type Deep = { c: { d: number } }
type Fn = { go(): number }
type FnA = { go: () => number; a: number }
const big: Big = { a: 1, b: 'b', c: { d: 2, e: 3 } }
const f1 = (x: Small): number => x.a
const f2 = (x: Mid): string => x.a + (x.b ?? '-')
const f3 = (x: Deep): number => { return x.c.d }
const f4 = (x: Fn): number => x.go()
const fa: FnA = { go: () => 5, a: 6 }
console.log(f1(big), f2(big), f3(big), big.c.d, f4(fa), f1(fa), f2(fa))
function gen<T extends Small>(x: T, y: Small): number { return y.a > x.a ? y.a : x.a }
console.log(gen(big, fa), gen(big, { a: 0 }))
const mixed: (Small | Fn)[] = [big, fa, { go: () => 8 }]
console.log(mixed.map((x) => ('go' in x ? x.go() : x.a)).join())
const held: Small[] = [big]; held.push(fa); console.log(big.a, held.length)
const u: unknown = big; const an: any = fa
console.log(f1(u as Small), f2(an as Mid), f4(an as Fn))
class Gen<T extends Small> { items: T[] = []; add(x: T): this { this.items.push(x); return this } first(): T { return this.items[0] } }
const gg = new Gen<Big>().add(big); console.log(gg.first().a, f2(gg.first()))
const pr = Promise.resolve(big).then((x: Small) => x.a + 1); pr.then((n) => console.log(n))
