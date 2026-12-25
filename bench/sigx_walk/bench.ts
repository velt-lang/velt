import { writeFileSync } from "velt/fs";
import { renderToString } from "../packages/server-renderer/src/server/index.ts";
import { build } from "../benchmarks/src/scenarios/build.ts";
import { buildJsx, type JsxScenarioName } from "../benchmarks/src/scenarios/build-jsx.tsx";
import type { ScenarioName } from "../benchmarks/src/adapters/types.ts";

// bench <out> <calls|jsx> <scenario> <warm> <samples> [inner]: ms of each sample of `inner` renders
async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const out = args[0];
  const mode = args[1];
  const scenario = args[2];
  const warm = Number(args[3]);
  const samples = Number(args[4]);
  const inner = args.length > 5 ? Number(args[5]) : 1;
  let html = "";
  const once = async (): Promise<string> => mode === "jsx"
    ? await renderToString(buildJsx(scenario as JsxScenarioName))
    : await renderToString(build(scenario as ScenarioName));
  for (let i = 0; i < warm; i++) html = await once();
  const times: string[] = [];
  for (let i = 0; i < samples; i++) {
    const t0 = performance.now();
    for (let k = 0; k < inner; k++) html = await once();
    times.push(((performance.now() - t0) / inner).toFixed(4));
  }
  writeFileSync(out, html);
  console.log(times.join(" "));
}
main();
