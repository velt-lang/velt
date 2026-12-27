// Node twin of record_part_compared.velt.
const raw = JSON.parse('{"id":{"b":1},"rows":[{"n":1}]}');
const c = raw;
console.log(c.id === raw.id, c.rows[0] === raw.rows[0]);
console.log(new Set([
    raw.id
]).has(c.id));
