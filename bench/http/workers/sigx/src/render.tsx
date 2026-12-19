// One request's render: a fresh sigx render of the page for the path, wrapped in a document.
// The data is built once per process (`createRenderer`), as a server would hold cached data.
import { renderToString } from "@sigx/server-renderer/server";
import { buildItems, buildRows, LargeTable, SmallPage } from "./pages";

const HEAD = '<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>sigx</title></head><body>';
const TAIL = "</body></html>";

export function createRenderer(): (path: string) => Promise<string | null> {
  const rows = buildRows(1000);
  const items = buildItems();
  return async (path: string): Promise<string | null> => {
    if (path === "/table") {
      const body = await renderToString(<LargeTable rows={rows} selected={7} />);
      return HEAD + body + TAIL;
    }
    if (path === "/small") {
      const body = await renderToString(<SmallPage user="Ada" items={items} />);
      return HEAD + body + TAIL;
    }
    return null;
  };
}
