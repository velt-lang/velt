class B { static c = 1; static st() { return 1; } }
const p: any = new Proxy(B as any, { get(t: any, k: any) { return t[k]; } });
console.log(Object.keys(p).join(","), JSON.stringify({ ...p }), Object.hasOwn(p, "st"), Object.hasOwn(p, "c"));
