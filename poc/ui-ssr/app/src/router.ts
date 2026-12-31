import { computed, signal } from "ui";

export type Page = "list" | "book" | "new" | "missing";

/** Where the page is. One per request on the server, one for the page in the browser. */
export class Router {
  readonly path = signal("/books");
  readonly page = computed(() => pageOf(this.path.value));
  /** Set in the browser: writes the address there. */
  onGo: ((path: string) => void) | null = null;

  /** The number in `/books/<number>`. */
  get id(): number {
    return Number(this.path.value.split("/")[2] ?? "0");
  }

  go(path: string): void {
    this.path.value = path;
    this.onGo?.(path);
  }
}

function pageOf(path: string): Page {
  if (path === "/" || path === "/books") {
    return "list";
  }
  if (path === "/books/new") {
    return "new";
  }
  return /^\/books\/\d+$/.test(path) ? "book" : "missing";
}

export function router(): Router {
  return new Router();
}
