// Node twin of record_literal_put_in_compared.velt.
const raw = JSON.parse('{"id":{"a":"x"},"n":1}');
const c = raw;
function use(x) {
    return x === raw;
}
raw.id = {};
console.log(use(c));
