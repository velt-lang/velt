const words = "the __proto__ of the __proto__ a constructor".split(" ");
const counts = {};
for (const w of words){
    counts[w] = 1;
}
console.log(counts, Object.keys(counts).length, "__proto__" in counts, Object.hasOwn(counts, "__proto__"));
const texts = {};
const flags = {};
const mixed = {};
for (const w of words){
    texts[w] = "text " + w;
    flags[w] = w.length > 3;
    mixed[w] = w.length;
}
console.log(texts, flags, mixed);
const key = words[1];
const literal = {
    [key]: 1,
    a: 2
};
literal[key] = 3;
console.log(literal, literal[key]);
literal[key] += 1;
literal[key]++;
console.log(literal[key], delete literal[key], Object.hasOwn(literal, key));
literal[key] = 6;
console.log(literal);
const copy = {
    ...{
        [key]: 7
    }
};
copy[key] = 8;
console.log(copy, Object.fromEntries([
    [
        key,
        "x " + key
    ]
]));
const bare = Object.create(null);
bare[key] = 9;
console.log(bare[key], Object.keys(bare).join());
const held = counts;
held[key] = 10;
held["other"] = 11;
console.log(Object.keys(held).join(), Object.hasOwn(held, key));
const own = literal;
own[key] = "text " + 12;
const defined = copy;
defined[key] = 13;
console.log(Object.keys(own).join(), copy[key]);
