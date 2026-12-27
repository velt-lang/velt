// A setting that names the `velt` program or chooses which debugger starts must be machine-scoped,
// so a folder's workspace settings cannot pick it (`npm test`).

import * as assert from "assert/strict";
import * as fs from "fs";
import * as path from "path";
import { test } from "node:test";

/** Settings that name a program to run, or the program that runs: machine scope only. */
const PROGRAM_SETTINGS = ["velt.serverPath", "velt.debug.engine"];

test("settings that name a program are machine-scoped", () => {
  const manifest = JSON.parse(
    fs.readFileSync(path.join(__dirname, "..", "..", "package.json"), "utf8"),
  );
  const properties = manifest.contributes.configuration.properties;
  for (const name of PROGRAM_SETTINGS) {
    const setting = properties[name];
    assert.ok(setting, `${name} is missing`);
    assert.equal(setting.scope, "machine", `${name} must have "scope": "machine"`);
  }
});
