// Node twin of record_compared_as_object.velt.
const raw = JSON.parse('{"name":"n","opts":{"deep":false,"q":1},"w":2}');
const cfg = raw;
console.log(cfg === raw, cfg.name, cfg.opts?.deep, cfg.by === undefined);
console.log(new Set([
    raw
]).has(cfg), JSON.stringify(cfg));
