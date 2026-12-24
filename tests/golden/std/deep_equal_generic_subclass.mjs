// Node twin of deep_equal_generic_subclass.velt: prints its .out.

import { isDeepStrictEqual as deepEqual } from "node:util";
class B {
    k = 1;
}
class G extends B {
    v;
    constructor(v){
        super();
        this.v = v;
    }
}
class P extends B {
    v;
    constructor(v){
        super();
        this.v = v;
    }
}
class H extends G {
    h = 1;
}
const one = new G(1);
const two = new G(2);
const again = new G(1);
console.log(deepEqual(one, one), deepEqual(one, again), deepEqual(one, two), deepEqual(two, one));
console.log(deepEqual(one, new B()), deepEqual(new B(), one), deepEqual(one, new P(1)));
console.log(deepEqual([
    one
], [
    two
]), deepEqual([
    one,
    two
], [
    again,
    two
]));
const s = new G("s");
const h = new H("s");
console.log(deepEqual(one, s), deepEqual(s, h), deepEqual(h, s), deepEqual(h, new H("s")));
console.log(deepEqual(h, new H("t")), deepEqual({
    b: one
}, {
    b: two
}));
const inner = new G(new G([
    one,
    h
]));
console.log(deepEqual(inner, new G(new G([
    again,
    h
]))), deepEqual(inner, new G(new G([
    two,
    h
]))));
two.k = 2;
console.log(deepEqual(two, new G(2)));
