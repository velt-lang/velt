// bench/param_loops.velt in Node.
function sieve(n) {
  const flags = [];
  for (let i = 0; i <= n; i++) flags.push(true);
  let count = 0;
  for (let i = 2; i <= n; i++) {
    if (flags[i]) {
      count++;
      for (let j = i * 2; j <= n; j += i) flags[j] = false;
    }
  }
  return count;
}

function dot(a, b, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i] * b[i];
  return s;
}

function fill(n, k) {
  const out = [];
  for (let i = 0; i < n; i++) out.push(i * k);
  return out;
}

function main() {
  let primes = 0;
  for (let r = 0; r < 20; r++) primes += sieve(1000000);
  const a = fill(1000, 1);
  let sum = 0;
  for (let r = 0; r < 20000; r++) sum += dot(a, a, 1000);
  console.log(primes, sum, a.length);
}
main();
