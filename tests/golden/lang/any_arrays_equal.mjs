// The Node twin of tests/golden/lang/any_arrays_equal.velt.
import { isDeepStrictEqual as deepEqual } from "node:util";
class B {
    k = 1;
}
class G extends B {
    v = 2;
}
function both(name, a, b) {
    console.log(name, deepEqual(a, b), deepEqual(b, a), deepEqual([
        a
    ], [
        b
    ]), deepEqual({
        a
    }, {
        a: b
    }));
}
both("union", [
    1
], [
    1
]);
both("any", [
    1,
    2
], [
    1,
    2
]);
both("other value", [
    1,
    2
], [
    1,
    "2"
]);
both("other length", [
    1
], [
    1,
    undefined
]);
both("empty", [], []);
both("base class", [
    new G()
], [
    new G()
]);
both("other class", [
    new B()
], [
    new G()
]);
both("null", [
    1,
    null
], [
    1,
    null
]);
both("null, undefined", [
    undefined
], [
    null
]);
both("tuple", [
    1,
    "a"
], [
    1,
    "a"
]);
both("nested", [
    [
        1
    ],
    [
        2
    ]
], [
    [
        1
    ],
    [
        2
    ]
]);
both("objects", [
    {
        x: 1
    }
], [
    {
        x: 1
    }
]);
both("NaN", [
    NaN
], [
    NaN
]);
both("-0", [
    0
], [
    -0
]);
both("typed array", new Uint8Array([
    1
]), [
    1
]);
both("typed arrays", new Uint8Array([
    1
]), new Uint16Array([
    1
]));
both("Buffer", Buffer.from([
    1
]), [
    1
]);
both("object", [
    1
], {
    "0": 1
});
const p = new Proxy([
    1,
    2
], {});
const q = new Proxy([
    1,
    2
], {});
const plain = [
    1,
    2
];
console.log(deepEqual(p, q), deepEqual(p, plain), deepEqual(plain, q));
const ring = [
    1
];
ring.push(ring);
const other = [
    1
];
other.push(other);
console.log(deepEqual(ring, other));
ring.pop();
other.pop();
