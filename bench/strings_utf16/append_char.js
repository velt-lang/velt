// One-character appends (same workload as append_char.velt): 1M `s += "x"` onto one string, the
// shape of a tokenizer or escaper copying a character at a time, with a strided checksum.
let s = "";
for (let i = 0; i < 1000000; i++) {
  s += "x";
}
let h = 0;
for (let i = 0; i < s.length; i += 97) {
  h = (h * 31 + s.charCodeAt(i)) % 1000000007;
}
console.log(`length=${s.length} hash=${h}`);
