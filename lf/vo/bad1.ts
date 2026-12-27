interface S { area(): number; name?(): string }
class X { area(): string { return 'x' } }
class Y { area(): number { return 1 } name = 5 }
class Z { area(a: number, b: number): number { return a + b } }
class P { private area(): number { return 1 } }
function f(s: S): number { return s.area() }
f(new X()); f(new Y()); f(new Z()); f(new P()); f({ area: 3 }); f({})
interface Bx<T> { get(): T }
class G<T> { constructor(public v: T) {} get(): T { return this.v } }
const b: Bx<string> = new G(1)
interface Ro { size: number }
class Q { get size(): string { return 'a' } }
const q: Ro = new Q()
const h: { item: { go(): number } } = { item: { go: () => 'a' } }
