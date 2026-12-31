#!/usr/bin/env bash
# Model B's benchmark programs: the data, the page by hand and the main programs are A's own files.
set -euo pipefail
cd "$(dirname "$0")"
. ../../env.sh
A=../../bench/velt/src
cp $A/{data.ts,hand.velt} src/
sed '/lowered/d; /^export async function listAsLowered/,/^}/d' $A/list.tsx > src/list.tsx
python3 ../../bench/for_b.py $A/main.velt src/main.velt
python3 ../../bench/for_b.py $A/server.tsx src/server.tsx
cat > src/shapes.tsx <<'T'
import { component, type Element } from "ui";
import type { SmallPageData, TableRow } from "./data";
import { Level, PlainLevel, SmallPage, Table } from "./pages";

export function small(page: SmallPageData): Element {
  return <SmallPage page={page} />;
}
export function table(rows: TableRow[]): Element {
  return <Table rows={rows} />;
}
export function deepPlain(): Element {
  return component(() => () => <PlainLevel depth={12} branching={3} />)({});
}
export function deep(): Element {
  return <Level depth={12} branching={3} />;
}
T
velt build --release -o ../../out/bench-b
velt build --release src/server.tsx -o ../../out/server-b
