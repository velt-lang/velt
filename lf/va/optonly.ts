interface O { name?(): string; tag?: string }
class A { tag = "t"; other = 1 }
class B { name(): string { return "b" } }
class C { z = 3 }
const l: any[] = [new A(), new B(), new C(), { q: 1 }];
for (const a of l) { const o = a as O; console.log(o.tag ?? "-", o.name ? o.name() : "-", o === a); o.tag = "set"; console.log(a.tag) }
