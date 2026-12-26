// Node twin of record_tuple_part_cloned.velt.
const raw = JSON.parse('{"list":[{"c":"x","z":1},7]}');
const d = raw;
d.tag = "t";
raw.list[0].c = "y";
const list = structuredClone(d.list);
const { list: l2, ...rest } = d;
console.log(JSON.stringify(d.list), JSON.stringify(list), l2[0]?.c, JSON.stringify(rest), JSON.stringify(raw));
const copy = list;
raw.list[0] = null;
console.log(d.list[0] === null, copy[0]?.c, d === raw);
