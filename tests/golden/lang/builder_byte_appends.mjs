// Node twin of builder_byte_appends.velt: the same program with its types removed.
const words = [];
for (let i = 0; i < 300; i++) {
  words.push(i % 3 == 0 ? `w"${i}"` : i % 3 == 1 ? `ünï ${i}` : "");
}
const text = JSON.stringify(words);
console.log(text.length, text.slice(0, 60), text.slice(text.length - 40));
const numbers = [];
for (let i = 0; i < 300; i++) {
  numbers.push(i % 4 == 0 ? -i : i % 4 == 1 ? i / 8 : i % 4 == 2 ? 0.5 - i : i * 1000);
}
const nums = JSON.stringify(numbers);
console.log(nums.length, nums.slice(0, 80), nums.slice(nums.length - 40));
for (let n = 0; n < 40; n++) {
  const small = [];
  for (let i = 0; i < n; i++) {
    small.push("q");
  }
  const s = JSON.stringify(small);
  if (s.length != (n == 0 ? 2 : 4 * n + 1)) {
    console.log("wrong length", n, s);
  }
}
console.log(JSON.stringify({ a: "\"", b: -1.5, c: [0.25, -0, 1e21, -3], d: { e: "" } }));
const many = [];
for (let i = 0; i < 150; i++) {
  many.push(i);
}
console.log(many);
console.log([many.slice(0, 101), many.slice(0, 112)]);
