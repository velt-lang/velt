// Node twin of builder_appends_std.velt: the same program, Velt's `JSON.parseValue` and typed
// `JSON.parse` written as Node's `JSON.parse`.

const cafe = "café crème brûlée, café noir 😀 café";
console.log("a-b-c-d".replace(/-/g, "+"), "a-b-c-d".replace(/-/, "+"));
console.log(cafe.replace(/café/g, "tea"), cafe.replace(/é/g, "e"), cafe.replace(/é/g, "e").length);
console.log(cafe.replace(/(caf)(é)/g, "$2$1"), cafe.replace(/😀/g, "[$&]"));
console.log("x😀y😀z".replace(/y/g, "😀"), "x😀y😀z".split(/y/).join("|"));
const longSubject = "0123456789".repeat(20) + "é" + "abcdefghij".repeat(20);
console.log(longSubject.replace(/5/g, "five").length, longSubject.replace(/é/, "E").slice(195, 210));

const pair = "😀";
console.log("ab".padStart(7, pair), "ab".padEnd(6, pair), "".padStart(3, pair).length);
console.log(pair.repeat(5), "é".repeat(30).length, "ab".repeat(0) === "");

console.log("ÀÉÎÕÜ straße ǅ".toLowerCase(), "àéîõü straße ǆ".toUpperCase());
console.log("ΑΣ ΟΔΟΣ".toLowerCase(), "x".repeat(40).toUpperCase().length);

console.log((255).toString(2), (123456789).toString(36), (-0.5).toString(2));
console.log((1e21).toFixed(2), (0.000001).toFixed(10), (123.456).toFixed(30));

const text = '{"a":[1,2.5,"é😀",{"b":null,"c":"' + "x".repeat(40) + '"}],"d":true}';
console.log(JSON.stringify(JSON.parse(text)));
const rows = JSON.parse('[{"id":1,"name":"Zoë","tags":["a","😀"]},{"id":2,"name":"' + "y".repeat(30) + '","tags":[]}]');
console.log(JSON.stringify(rows), JSON.stringify(rows, null, 2).length);

const nested = {
  title: "a value long enough to break across lines when printed",
  items: [1, 2, 3, "four", { five: 5, six: "six six six six six" }],
  more: { deeper: { deepest: "the end of the line is near, very near" } },
};
console.log(nested);
console.log("prefix", nested);
