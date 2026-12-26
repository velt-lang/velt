class A { static st() { return 1; } static c = 1; }
const a: any = A;
const seen: any[] = [Date, Map, Error, Math.max, JSON, Promise, A, () => 1, async () => 2];
for (const s of seen) console.log(Object.hasOwn(s, "zz"));
