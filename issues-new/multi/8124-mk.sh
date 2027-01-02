mkdir -p real/packages/a/src real/packages/b/src && ln -s real via
printf 'import type { Workspace } from "velt/package";\nexport const workspace: Workspace = { members: ["packages/*"] };\n' > real/velt.workspace.velt
printf 'import type { Package } from "velt/package";\nexport const pkg: Package = { name: "a", version: "0.1.0", dependencies: { b: "workspace" } };\n' > real/packages/a/package.velt
printf 'import type { Package } from "velt/package";\nexport const pkg: Package = { name: "b", version: "0.1.0" };\n' > real/packages/b/package.velt
echo 'export function two(): i64 { return 2; }' > real/packages/b/src/lib.velt
printf 'import { two } from "b";\n\nconsole.log(two());\n' > real/packages/a/src/main.velt
