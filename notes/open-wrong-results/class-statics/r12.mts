class A { static c = 3; static st() { return 1; } }
console.log(Object.hasOwn(A, "st"), Reflect.ownKeys(A).join(","), Object.keys(A).join(","));
for (const k in A) console.log(k);
const o: object = A; console.log(Object.hasOwn(o, "st"), Reflect.ownKeys(o).join(","));
