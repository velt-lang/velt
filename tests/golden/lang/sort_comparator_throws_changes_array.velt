// A comparator that changes the array it sorts by another name, or sorts it, and then throws: the
// elements are in their old order, and what it added comes after them, as in Node (#7066).
const mk = (n: number): string[] => { const a: string[] = []; for (let i = 0; i < n; i++) a.push(`s${(i * 7) % 11}`); return a; };
for (const n of [3, 20, 30]) {
  let calls = 0;
  const xs = mk(n); const ys = xs;
  try { xs.sort((a, b) => { calls++; if (calls <= 3) ys.push(`p${calls}`); if (calls === 6 || calls === n - 1) throw new Error("x"); return a < b ? -1 : 1; }); } catch (e) {}
  console.log(n, "pushed", xs.length - n, xs.slice(0, n).join() === mk(n).join(), xs.slice(n).join());
  const zs = mk(n); const ws = zs; calls = 0;
  try { zs.sort((a, b) => { calls++; if (calls === 2) { const c = ws.slice(); c.sort((p, q) => (p < q ? 1 : -1)); } if (calls > 2) throw new Error("x"); return 0; }); } catch (e) {}
  console.log(n, "nested", zs.join() === mk(n).join());
  const qs = mk(n); const qr = qs; calls = 0;
  try { qs.sort((a, b) => { calls++; if (calls === 2) { try { qr.sort((p, q) => { throw new Error("in"); }); } catch (e) {} } if (calls > 2) throw new Error("x"); return 0; }); } catch (e) {}
  console.log(n, "same array", qs.join() === mk(n).join());
  const nums = mk(n).map((s) => Number(s.slice(1))); const was = nums.join(); calls = 0;
  try { nums.sort((a, b) => { calls++; if (calls > 2) throw new Error("x"); return b - a; }); } catch (e) {}
  console.log(n, "nums", nums.join() === was);
}
