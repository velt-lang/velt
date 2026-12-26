// Node twin of record_literal_put_in.velt.
const raw = JSON.parse('{"id":{"a":"x"},"n":1}');
const c = raw;
c.n = 5;
raw.id = {};
console.log(raw.n);
