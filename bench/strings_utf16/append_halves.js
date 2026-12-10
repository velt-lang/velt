// Surrogate halves appended one at a time (same workload as append_halves.velt): 100k
// `s += hi; s += lo` pairs, each low half joining the high one before it into one code point, as
// a loop of `String.fromCharCode` over UTF-16 units does, with a strided checksum.
const hi = String.fromCharCode(0xd83d);
const lo = String.fromCharCode(0xde00);
let s = "";
for (let i = 0; i < 100000; i++) {
  s += hi;
  s += lo;
}
let h = 0;
for (let i = 0; i < s.length; i += 97) {
  h = (h * 31 + s.charCodeAt(i)) % 1000000007;
}
console.log(`length=${s.length} hash=${h} last=${s.codePointAt(s.length - 2)}`);
