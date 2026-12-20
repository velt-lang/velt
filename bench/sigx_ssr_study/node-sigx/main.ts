// Node 22 + sigx as published (npm): renderToString(build(scenario)) from sigx's own benchmark
// trees (scenarios/build.ts, data.ts copied unchanged), timed as ../bench.ts times the
// string-template version: main <time|count> <scenario|all> <n> <out dir>.
import { writeFileSync } from "node:fs";
import { renderToString } from "@sigx/server-renderer/server";
import { build } from "./scenarios/build.ts";
import type { ScenarioName } from "./adapters/types.ts";

const SCENARIOS: ScenarioName[] = ["small-page", "large-table-1k", "large-table", "deep-tree"];

async function main(): Promise<void> {
  const [mode, which, nText, outDir] = process.argv.slice(2);
  const n = Number(nText);
  for (const scenario of SCENARIOS) {
    if (which != "all" && which != scenario) continue;
    let html = "";
    if (mode == "count") {
      for (let i = 0; i < n; i++) html = await renderToString(build(scenario));
    } else {
      const warm = Math.max(5, Math.floor(n / 2));
      for (let i = 0; i < warm; i++) html = await renderToString(build(scenario));
      const times: number[] = [];
      for (let i = 0; i < n; i++) {
        const t0 = performance.now();
        html = await renderToString(build(scenario));
        times.push(performance.now() - t0);
      }
      times.sort((a, b) => a - b);
      console.log(JSON.stringify({ scenario, bytes: html.length, median_ms: +times[Math.floor(n / 2)].toFixed(4), min_ms: +times[0].toFixed(4), n }));
    }
    writeFileSync(outDir + "/" + scenario + ".html", html);
  }
}

main();
