// Node twin of json_value_as_id_includes.velt.
const v = JSON.parse('{"w":1,"h":2}');
const xs = [
    v
];
console.log(xs.includes(v), xs.indexOf(v));
