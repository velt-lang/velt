import { signal } from "ui";

/** Where the page is. One per request on the server, one for the page in the browser. */
export class Router {
  readonly path = signal("/books");

  go(path: string): void {
    this.path.value = path;
  }
}

export function router(): Router {
  return new Router();
}
