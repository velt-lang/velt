// Node twin of in_symbol_record.velt.
const r = {
    q: 1
};
console.log(Symbol.iterator in r, Symbol.asyncIterator in r, "q" in r);
function isIterable(x) {
    return x != null && typeof x === "object" && Symbol.iterator in x;
}
const q = {
    a: "b"
};
q["[Symbol.iterator]"] = "text";
console.log(isIterable(q), isIterable([
    1
]), isIterable(new Map()), isIterable(null));
const keyed = {
    a: 1
};
keyed[Symbol.iterator] = ()=>1;
console.log(isIterable(keyed), Symbol.toStringTag in keyed, Object.keys(keyed).join());
