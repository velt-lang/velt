// `join` of an `any[]`: texts beside every other kind of element, arrays in arrays, one that
// holds itself (alone, twice and through another), and a surrogate pair split over two elements.
const text = "text";
const list = ["a", text, "", 1, -0, true, null, undefined, "z"];
console.log(list.join(), list.join(""), list.join(" - "));

const inner = ["x", ["y", "w"]];
const outer = ["o", inner, inner, [], "p"];
console.log(outer.join("|"), String(outer));

const self = ["s"];
self.push(self, "t", self);
console.log(self.join("-"));
const there = ["there"];
const back = ["back", there, "end"];
there.push(back);
console.log(back.join(";"), there.join(";"), [back, there].join("/"));

const halves = ["😀".charAt(0), "😀".charAt(1), "é"];
console.log(halves.join(""), halves.join("").length, halves.join("+").length);

const long = [];
for (let i = 0; i < 50; i++) {
  long.push(i % 5 === 0 ? i : "a longer text than fits in a string itself");
}
console.log(long.join(", ").length, [text, "only"].join(text), [].join("x") === "");
