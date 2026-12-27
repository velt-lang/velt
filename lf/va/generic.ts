interface Bx<T> { get(): T; v: T }
class A<T> { constructor(public v: T) {} get(): T { return this.v } }
class N<T> { extra = 1; constructor(public v: T) {} get(): T { return this.v } put(x: T): void { this.v = x } }
function as_<T>(a: any): Bx<T> { return a as Bx<T> }
const p: any = new A(1), q: any = new N("s"), r: any = new N<number[]>([1]);
const x = as_<number>(p), y = as_<string>(q), z = as_<number[]>(r);
x.v = 5; y.v = "t"; z.v.push(2); z.v = [...z.v, 3];
console.log(p.v, q.get(), r.v.length, x.get(), y === q);
class Keep<T> { items: T[] = []; add(a: any): void { this.items.push(a as T) } }
type Pt = { a: number }
const k = new Keep<Pt>(); const o: any = { a: 1, b: 2 }; k.add(o); k.items[0].a = 9; console.log(o.a, o.b)
