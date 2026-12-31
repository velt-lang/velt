import { component, type Element } from "ui";
import type { SmallPageData, TableRow } from "./data";
import { CxTable, Level, SmallPage, Table } from "./pages";

export function small(page: SmallPageData): Element {
  return component(() => <SmallPage page={page} />);
}

export function table(rows: TableRow[]): Element {
  return component(() => <Table rows={rows} />);
}

export function cxTable(rows: TableRow[]): Element {
  return component(() => <CxTable rows={rows} />);
}

export function deep(): Element {
  return component(() => <Level depth={12} branching={3} />);
}

