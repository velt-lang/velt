// Node twin of json_value_as_map_get.velt.
const m = new Map();
m.set("a", JSON.parse('{"w":1,"h":2}'));
console.log(m.get("a").w);
