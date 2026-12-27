interface Node1 { next: Node1 | null; val(): number }
class L1 implements Node1 { next: Node1 | null = null; constructor(private n: number) {} val(): number { return this.n } }
function sum(n: Node1 | null): number { let s = 0; while (n) { s += n.val(); n = n.next } return s }
interface Holder { item: Inner; hid(): number }
interface Inner { tag: string; go(): Outer }
interface Outer { inner: Inner; depth: number; oid(): number }
class In implements Inner { tag = 'in'; go(): Outer { return new Out(this) } }
class Out implements Outer { oid(): number { return 1 } depth = 1; constructor(public inner: Inner) {} }
class Ho implements Holder { hid(): number { return 2 } item: Inner = new In() }
function walk(h: Holder): string { const o = h.item.go(); return o.inner.tag + o.depth + o.inner.go().inner.tag }
const a = new L1(1); a.next = new L1(2); if (a.next) a.next.next = { next: null, val: () => 10 }
console.log(sum(a)); console.log(walk(new Ho()))
const hs: Holder[] = []; const make = (): Holder => new Ho(); hs.push(make()); console.log(walk(hs[0]))
const p: Promise<Holder> = (async () => new Ho())(); p.then((h) => console.log(walk(h)))
