import { computed, signal } from "ui";

export type Place = { page: "list" } | { page: "book"; id: number } | { page: "new" } | { page: "missing" };

/** Where the page is. One per request on the server, one for the page in the browser. */
export class Router {
  readonly path = signal("/books");
  readonly place = computed(() => placeOf(this.path.value));
  /** Set in the browser: writes the address there. */
  onGo: ((path: string) => void) | null = null;

  go(path: string): void {
    this.path.value = path;
    this.onGo?.(path);
  }
}

function placeOf(path: string): Place {
  if (path === "/" || path === "/books") {
    return { page: "list" };
  }
  if (path === "/books/new") {
    return { page: "new" };
  }
  const book = /^\/books\/(\d+)$/.exec(path);
  return book === null ? { page: "missing" } : { page: "book", id: Number(book[1]) };
}

export function router(): Router {
  return new Router();
}
