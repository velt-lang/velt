class A { static name = "n"; static c = 1; static st() { return 1; } }
console.log(Reflect.ownKeys(A as any).join(","));
