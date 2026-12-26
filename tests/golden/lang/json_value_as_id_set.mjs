// Node twin of json_value_as_id_set.velt.
const v = JSON.parse('{"w":1,"h":2}');
const set = new Set();
set.add(v);
set.add(v);
console.log(set.size);
