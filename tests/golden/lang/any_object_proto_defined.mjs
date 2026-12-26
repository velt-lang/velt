// check: no leaks
// `hasOwnProperty` called on an `any` that `Object.defineProperty` gave one is that (#6581).
const defined = {};
Object.defineProperty(defined, "hasOwnProperty", { value: (k) => "own " + k });
console.log(defined.hasOwnProperty("b"), defined.propertyIsEnumerable("b"));
const plain = { b: 1 };
console.log(plain.hasOwnProperty("b"), plain.toString());
export {};
