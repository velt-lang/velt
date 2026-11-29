// The Node twin of record_write_frozen_unrelated.velt.
const settings = {};
settings["f"] = 1;
const extra = { f: 0 };
const key = "f";
extra[key] = 2;
delete extra.f;
const frozen = Object.freeze({ f: 3 });
console.log(settings.f, Object.keys(extra).length, frozen.f);
