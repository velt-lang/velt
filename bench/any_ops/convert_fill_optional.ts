// Conversions from `any` to an object type whose fields are all optional (convert_fill.ts has
// required ones); every source has a key the type lacks.
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill_optional.ts`.
type Flat = { v?: number; name?: string };
function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 100; i++) srcs.push({ name: "n" + i, v: i, extra: true });
  let n = 0;
  for (let r = 0; r < 2000; r++) for (const s of srcs) { const f: Flat = s; n += f.v ?? 0; }
  console.log(n);
}
main();
