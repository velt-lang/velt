// Node twin of json_value_as_id_given.velt.
const v = JSON.parse('{"w":1,"h":2}');
const s = v;
console.log(s === v, v === s);
