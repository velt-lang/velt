// Node twin of record_optional_parts_compared.velt.
const raw = JSON.parse('{"p":{},"n":1}');
const c = raw;
console.log(c === raw, new Map([
    [
        c,
        1
    ]
]).get(raw));
