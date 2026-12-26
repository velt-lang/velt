class A { static c = 3; } class B extends A {}
class C { static c = 1; static st() { return 1; } }
const b: any = B, c: any = C;
c.extra = 1; b.x = 2;
for (const k in b) console.log(k); for (const k in c) console.log(k);
console.log(Reflect.ownKeys(c).join(","), Reflect.ownKeys(b).join(","));
