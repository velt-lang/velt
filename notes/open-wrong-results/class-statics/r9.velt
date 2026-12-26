class A { static c = 3; static st() { return 1; } } class B extends A { static e = 2; }
const b: any = B; console.log(JSON.stringify({ ...b }), JSON.stringify(Object.entries(b)), JSON.stringify(Object.assign({}, b)));
const { e, ...rest } = b; console.log(e, JSON.stringify(rest));
