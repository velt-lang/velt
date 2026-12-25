// Node twin of json_parse_reviver.velt.
const seen = [];
const plus = JSON.parse('{"a":1,"b":[1,2,{"c":"x"}],"d":null}', (key, value) => {
  seen.push(key + ":" + typeof value);
  return typeof value === "number" ? value + 1 : value;
});
console.log(plus, seen.join(" "));
console.log(JSON.parse('{"a":1,"b":{"a":2,"c":3}}', (k, v) => k === "a" ? void 0 : v));
console.log(JSON.parse("[1,2]", (k, v) => k === "" ? v.length : v));
console.log(JSON.parse("[1,2]", (k, v) => k === "" ? void 0 : v) === void 0);
console.log(JSON.parse("5", (_k, v) => v * 2), JSON.parse("[3]", () => "all"));
const made = JSON.parse(
  '{"at":"2020-01-01T00:00:00.000Z","m":{"$map":[["a",1]]}}',
  (k, v) => k === "at" ? new Date(v) : v && typeof v === "object" && "$map" in v ? new Map(v.$map) : v
);
console.log(made.at instanceof Date, made.at.getTime(), made.m instanceof Map, made.m.get("a"));
const row = JSON.parse(
  '{"at":"2020-01-01T00:00:00.000Z","n":2}',
  (k, v) => k === "at" ? new Date(v) : v
);
console.log(row.at.getTime(), row.n + 1);
const guard = (key, value) => key === "__proto__" || key === "constructor" ? void 0 : value;
const SUSPECT = /"(?:__proto__|constructor)"\s*:/;
const guarded = (text) => SUSPECT.test(text) ? JSON.parse(text, guard) : JSON.parse(text);
console.log(guarded('{"a":1,"constructor":{"x":1},"c":{"__proto__":2,"d":3}}'), guarded("[1]"));
function twice(key, value) {
  return typeof value === "number" ? value * 2 : value;
}
console.log(JSON.parse("[1,[2]]", twice));
console.log(JSON.parse('{"a":[1]}', function(key, value) {
  return Array.isArray(value) ? value.length + 10 : value;
}));
const holders = [];
JSON.parse('{"a":1,"b":[2]}', function(_key, value) {
  holders.push(Object.keys(this).length);
  return value;
});
console.log(holders);
try {
  JSON.parse("[1]", (k, v) => {
    if (k === "0") {
      throw new RangeError("no " + v);
    }
    return v;
  });
} catch (e) {
  console.log(e.name, e.message);
}
try {
  JSON.parse("[1", (_k, v) => v);
} catch (e) {
  console.log(e instanceof SyntaxError);
}
