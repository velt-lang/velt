const d = {};
Object.defineProperty(d, "x", {
    value: 1
});
console.log(Object.hasOwn(d, "x"), "x" in d, d.hasOwnProperty("x"), d.propertyIsEnumerable("x"), Object.keys(d).length);
Object.defineProperty(d, "toString", {
    value: 1
});
console.log(Object.hasOwn(d, "toString"), Object.hasOwn(d, "valueOf"));
