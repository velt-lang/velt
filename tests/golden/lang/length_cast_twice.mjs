// The Velt program's integer conversions, as JavaScript writes them: a number saturates, an integer
// wraps (`wrapU8`).
const within = (min, max) => (n) => Math.min(Math.max(n, min), max);
const u8 = within(0, 255), i8 = within(-128, 127), u16 = within(0, 65535), u32 = within(0, 4294967295);
const i32 = within(-2147483648, 2147483647), wrapU8 = (n) => n & 255;
const xs = [];
for (let i = 0; i < 300; i++) xs.push(i);
const s = "x".repeat(300);
const m = new Map();
for (const x of xs) m.set(x, x);
const st = new Set(xs);
console.log(i32(u8(xs.length)), i8(xs.length), u8(xs.length));
console.log(i32(u8(s.length)), u32(u8(m.size)), i32(i8(st.size)));
console.log(i32(u8(xs.push(300))), i32(i8(s.charCodeAt(0))));
console.log(i32(u8(s.indexOf("y"))), u32(u16(s.indexOf("y"))), u32(s.indexOf("y")));
console.log(i32(wrapU8(i32(xs.length))));
console.log(i32(u8(xs.length)) == 255, xs[u8(xs.length)], u8(xs.length) + 1);
console.log(i32(xs.length), i32(xs.length), u8(xs.length), i32(xs.length));
