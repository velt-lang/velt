const s = "Hello";
console.log(s[0], s[s.length - 1], s[5], s[-1], s[1.5], s[NaN]);
function at(x, k) {
    return x[k];
}
console.log(at("abc", 1), at([
    1,
    2,
    3
], 1), at("abc", 7), at("", 0));
const o = {
    name: "Ada",
    tags: [
        "xy",
        "z"
    ],
    n: 5
};
console.log(o.name[0] + ".", o.tags[0][1], o.tags[1][1], typeof o.name[0], typeof o.name[9]);
for(let i = 0; i < o.name.length; i++){
    console.log(i, o.name[i], o.name[i] === o.name.charAt(i));
}
const words = [
    "héllo",
    "naïve",
    "日本",
    7
];
console.log(words.map((w)=>typeof w === "string" ? w[1] : w).join());
console.log(o.name?.[1], o.missing?.[1]);
let out = "";
const text = "abc";
for(let i = text.length - 1; i >= 0; i--){
    out += text[i];
}
console.log(out, text[0].toUpperCase() + text.slice(1));
