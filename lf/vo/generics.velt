interface Box<T> { get(): T; put?(v: T): void }
interface Named<K> { key: K; label(k: K): string }
class A<T> implements Box<T> { constructor(public v: T) {} get(): T { return this.v } }
class B<T> implements Box<T> { constructor(public v: T) {} get(): T { return this.v } put(v: T): void { this.v = v } }
class N<K> implements Named<K> { constructor(public key: K) {} label(k: K): string { return `${k}/${this.key}` } }
function use<T>(b: Box<T>, v: T): T { if (b.put) b.put(v); return b.get() }
console.log(use<number>(new A(1), 2), use<number>(new B(1), 2), use<string>(new B('a'), 'b'))
function lab<K>(n: Named<K>, k: K): string { return n.label(k) }
console.log(lab<string>(new N('x'), 'y'), lab<number>(new N(1), 2))
function wrap<T>(x: T): Box<T> { return new B<T>(x) }
console.log(use(wrap([1, 2]), [3]).length, use(wrap(true), false))
