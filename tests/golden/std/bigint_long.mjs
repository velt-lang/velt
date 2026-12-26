// The same as bigint_long.velt, for Node.
function digitSum(text) {
  let sum = 0;
  for (let i = 0; i < text.length; i++) {
    sum += text.charCodeAt(i) - 48;
  }
  return sum;
}

for (const digits of [100, 3000, 3100, 20000, 100000]) {
  const text = "9876543210".repeat(digits / 10);
  const a = BigInt(text);
  console.log(digits, a.toString() == text, a % BigInt(1000000007));
  const b = a * a + BigInt(12345);
  console.log(b / a == a, b % a, digitSum(b.toString()));
}
const long = (BigInt(1) << BigInt(1600000)) - BigInt(1);
const square = (BigInt(1) << BigInt(3200000)) - (BigInt(1) << BigInt(1600001)) + BigInt(1);
console.log(long * long == square, long * (long - BigInt(2)) == square - BigInt(2) * long);
