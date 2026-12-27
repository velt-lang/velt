interface Named { name: string }
class C { name = "c"; #p = 1; peek(): number { return this.#p } }
const u: unknown = new C(); const n = u as Named; n.name = "d"; console.log((u as C).name, (u as C).peek());
const v: unknown = { name: "l", f() { return this.name } }; const m = v as Named & { f(): string }; m.name = "z"; console.log(m.f())
