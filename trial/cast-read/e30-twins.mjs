import { stripTypeScriptTypes } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
for (const n of ["borrow","observed","await"]) {
  const name = "cast_field_" + n;
  let source = readFileSync(name + ".velt", "utf8");
  if (n === "await") source = source.replace("await spawn(replace(d))","await replace(d)");
  if (n === "borrow") {
    source = source.replace("  return (d.geometry as Rect).width;", [
      "  // Velt checks the assertion at run time.",
      "  if (!(d.geometry instanceof Rect)) {",
      "    throw new TypeError('type assertion failed: the value is not of type `Rect`');",
      "  }",
      "  return d.geometry.width;"
    ].join("\n"));
  }
  writeFileSync(name+".mjs",stripTypeScriptTypes(source,{mode:"transform"}));
}
