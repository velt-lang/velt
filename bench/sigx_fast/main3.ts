/**
 * #379 option B prototype driver: main3 <out dir> <scenario> <renders> <base|fast|mixed> [warmup].
 * Renders the JSX scenario (build-jsx.tsx) with sigx's renderToString `warmup` times, then
 * `renders` times, timed; prints the mean ms per render of the timed renders and writes the last
 * HTML to <out>/<variant>-<scenario>.html. `fast`/`mixed` attach the writers of fast.ts first.
 * The same source runs on Velt and (bundled with esbuild) on Node.
 */
import { writeFileSync } from "velt/fs";
import { renderToString } from "../../packages/server-renderer/src/server/index.ts";
import { buildJsx, type JsxScenarioName } from "../../benchmarks/src/scenarios/build-jsx.tsx";
import { installFast, writersAttached } from "./fast.ts";

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const outDir = args[0];
  const scenario = args[1] as JsxScenarioName;
  const renders = Number(args[2]);
  const variant = args[3];
  const warmup = args.length > 4 ? Number(args[4]) : 0;
  if (variant !== "base") {
    installFast(variant === "mixed");
    console.error("writers: " + writersAttached());
  }
  let html = "";
  for (let i = 0; i < warmup; i++) {
    html = await renderToString(buildJsx(scenario));
  }
  const t0 = performance.now();
  for (let i = 0; i < renders; i++) {
    html = await renderToString(buildJsx(scenario));
  }
  const ms = (performance.now() - t0) / renders;
  writeFileSync(outDir + "/" + variant + "-" + scenario + ".html", html);
  console.log(variant + " " + scenario + " ms/render " + ms.toFixed(3) + " bytes " + html.length);
}

main();
