// An optional field beside a type parameter (`P & { extra?: S }`) reads as `S | undefined` in a
// generic body, whatever kind of type `S` is. Expected output: Node's.
class K {
    v = 7;
    name = "k";
}
function read(props) {
    return props.extra;
}
function orNull(props) {
    return props.extra ?? null;
}
function req(props) {
    return props.extra;
}
console.log(read({ size: 1, extra: "a" }), read({ size: 1 }), read({ size: 1, extra: undefined }));
console.log(read({ size: 1, extra: 3 }), read({ size: 1 }));
console.log(read({ size: 1, extra: false }), read({ size: 1 }));
const k = new K();
console.log(read({ size: 1, extra: k }) === k, read({ size: 1 }));
const arr = [1, 2];
console.log(read({ size: 1, extra: arr }) === arr, read({ size: 1 }));
console.log(read({ size: 1, extra: () => 5 })?.(), read({ size: 1 }) === undefined);
console.log(read({ size: 1, extra: 4 }), read({ size: 1, extra: "s" }), read({ size: 1 }));
console.log(read({ size: 1, extra: null }), read({ size: 1 }), read({ size: 1, extra: "n" }));
console.log(read({ size: 1, extra: { x: 3 } }), read({ size: 1, extra: [1, "t"] }));
console.log(orNull({ size: 1, extra: "a" }), orNull({ size: 1 }));
console.log(orNull({ size: 1, extra: 3 }), orNull({ size: 1 }));
console.log(req({ size: 1, extra: undefined }), req({ size: 1, extra: null }), req({ size: 1, extra: k }).v);
console.log(read({ size: 1, extra: "inferred" }), read({ size: 2, extra: 9 }));
console.log(1, read({ size: 1 }), read({ size: 1, extra: new Map([["a", 1]]) }));
