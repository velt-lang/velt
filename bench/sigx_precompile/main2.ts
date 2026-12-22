/**
 * Renders one scenario N times, from build.ts's jsx() calls or from build-jsx.tsx's JSX:
 * main2 <out dir> <calls|jsx> <scenario> [renders]. Writes the last HTML to <out>/<mode>-<scenario>.html.
 */
import { writeFileSync } from "velt/fs";
import { renderToString } from "../../packages/server-renderer/src/server/index.ts";
import { build } from "../../benchmarks/src/scenarios/build.ts";
import { buildJsx, type JsxScenarioName } from "../../benchmarks/src/scenarios/build-jsx.tsx";
import type { ScenarioName } from "../../benchmarks/src/adapters/types.ts";

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const outDir = args[0];
  const mode = args[1];
  const scenario = args[2];
  const renders = args.length > 3 ? Number(args[3]) : 1;
  let html = "";
  for (let i = 0; i < renders; i++) {
    html = mode === "jsx"
      ? await renderToString(buildJsx(scenario as JsxScenarioName))
      : await renderToString(build(scenario as ScenarioName));
  }
  writeFileSync(outDir + "/" + mode + "-" + scenario + ".html", html);
}

main();
