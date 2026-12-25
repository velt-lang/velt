// Conversions from `any` to an object type with an object and an array field, from objects with a
// key it lacks.
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill_objects.ts`.
type In = { a: number };
type Flat = { p: In; q: number[] };
function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 100; i++) { const p: In = { a: i }; const q: number[] = [i]; srcs.push({ p, q, extra: true }); }
  let n = srcs[0].q === null ? 1 : 0;
  for (let r = 0; r < 1000; r++) for (const s of srcs) { const f: Flat = s; n += f.p.a + f.q[0]; }
  console.log(n);
}
main();
