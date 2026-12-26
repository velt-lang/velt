class B { static c = 1; static st() { return 1; } }
const p: any = new Proxy(B as any, {});
console.log(Reflect.ownKeys(p).join(","));
console.log(Object.keys(p).join(","));
