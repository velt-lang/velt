// The Node twin of tests/golden/std/bigint_any_text.velt (the same program without its types).
const vals = [BigInt(0), BigInt(1), BigInt(-1), BigInt(31), BigInt(255), BigInt(-255), BigInt("123456789012345678901234567890")];
const texts = ["", " ", "\n\t", "0", "-0", "+0", "000", "-000", "+", "-", "0x", "0X1F", "0x1f", "0x1F", "0XFF", "0b11111", "0B11111", "0o37", "0O37",
  "0b2", "0o8", "0xg", "0x+1", "-0x1f", "+0b1", "00x1", "1_0", "1n", "1.0", "1e3", "Infinity", "\u00a031\ufeff", "\u212a", "0x\u212a", "0\u212ax", "3\u0661", "\uff11", "é", "31é",
  "255", "0000255", "-255", "+255", "- 255", "123456789012345678901234567890", "123456789012345678901234567891", "0x18EE90FF6C373E0EE4E3F0AD2", "0x18ee90ff6c373e0ee4e3f0ad2",
  "0x0", "0x00", "0b0", "0X00FF", "0x/", "0x:", "0x@", "0xG", "0x`", "0Y1", "0\u0018" + "1", "z", "0z", "a"];
for (const t of texts) {
  let line = "";
  for (const v of vals) {
    const a = v;
    const s = t;
    line += (a < s ? "<" : "") + (a > s ? ">" : "") + (a <= s ? "l" : "") + (s >= a ? "g" : "") + (a == s ? "=" : "") + (s < a ? "s" : "") + (a != s ? "!" : "") + " ";
  }
  console.log(JSON.stringify(t) + ": " + line);
}
