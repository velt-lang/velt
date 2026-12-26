class A { static c = 1; static st() { return 1; } }
const d: any = Reflect.getOwnPropertyDescriptor(A as any, "st");
console.log(d === undefined, d?.enumerable);
