// Node twin of record_nested_arrays_compared.velt.
const raw = JSON.parse('{"id":{"a":[["k"]]},"n":1}');
const c = raw;
console.log(c === raw, new Map([
    [
        c,
        1
    ]
]).get(raw));
