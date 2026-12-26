// Node twin of json_value_as_id_nested.velt.
const v = JSON.parse('{"at":{"x":1},"n":2}');
const s = v;
const t = v;
console.log(s === t, s.at === t.at);
