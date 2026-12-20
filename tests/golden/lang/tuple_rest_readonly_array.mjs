// Node twin of tuple_rest_readonly_array.velt (tsc's output).
"use strict";
// A tuple with a spread of a type parameter (`[X, ...A]` in a generic body) where a read-only
// array is expected: a view of each instantiation's tuple, as `t as unknown as readonly
// unknown[]` makes one, when every element it may hold fits the array's element type. Also as
// a function's result (a getter of such a tuple) and in an overload signature whose
// implementation takes a getter of `readonly unknown[]` (sigx's useData, #379). Node twin:
// tuple_rest_readonly_array.mjs.
function count(t) {
    const u = t;
    t[0] = t[0] + "!";
    return `${u.length} ${String(u[0])} ${String(u[u.length - 1])}`;
}
console.log(count(["a", 1, true]), count(["b"]));
function fromReadonly(t, last) {
    const u = t;
    return u.length + last.length;
}
console.log(fromReadonly(["a", 2], "xy"));
function bounded(t) {
    const u = t;
    return u.map((x) => typeof x).join(",");
}
console.log(bounded(["a", 1, 2]));
function viaGetter(get) {
    const h = get;
    const r = h();
    return r ? r.length : -1;
}
console.log(viaGetter(() => ["a", 1]), viaGetter(() => false));
function useData(keyArg) {
    if (typeof keyArg === "string") {
        return "static " + keyArg;
    }
    const k = keyArg();
    if (!k) {
        return "idle";
    }
    return "tuple " + k.length;
}
const add = Object.assign((n) => n + 1, { __key: "s/add" });
console.log(useData("a"));
console.log(useData(() => [add, 2]));
console.log(useData(() => false));
