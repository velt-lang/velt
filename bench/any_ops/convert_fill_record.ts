// Conversions from `any` to an object type from records (`Object.create(null)`, keys set by name)
// with a key the type lacks.
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill_record.ts`.
type Flat = { v: number; name: string };
function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 100; i++) { const o: any = Object.create(null); o.name = "n" + i; o.v = i; o.extra = true; srcs.push(o); }
  let n = 0;
  for (let r = 0; r < 1000; r++) for (const s of srcs) { const f: Flat = s; n += f.v; }
  console.log(n);
}
main();
