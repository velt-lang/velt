// The Velt program's integer conversions, as JavaScript writes them.
const u8 = (n) => n & 255, i8 = (n) => (n << 24) >> 24, u16 = (n) => n & 65535, u32 = (n) => n >>> 0, i32 = (n) => n | 0;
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
console.log(i32(u8(i32(xs.length))));
console.log(i32(u8(xs.length)) == 45, xs[u8(xs.length)], u8(xs.length) + 1);
console.log(i32(xs.length), i32(xs.length), u8(xs.length), i32(xs.length));
