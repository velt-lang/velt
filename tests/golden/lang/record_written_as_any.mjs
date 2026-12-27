// Node twin of record_written_as_any.velt.
const raw = JSON.parse('{"name":"a","address":{"city":"x"}}');
const user = raw;
raw.name = "b";
console.log(user.name);
