// The app's list page, whole: header, 100 books loaded, the data for the browser.
import { StringBuilder, escapeHtml } from "velt/text";
import { Cx, pageText } from "ui/render";
import { App } from "app/App";
import { api, type Api, type Book as AppBook, type NewBook, type Review } from "app/api";
import type { Book } from "./data";
import { listLowered } from "./lowered";

class Given implements Api {
  private list: Book[];
  constructor(list: Book[]) {
    this.list = list;
  }
  async books(): Promise<AppBook[]> {
    return this.list;
  }
  async book(id: number): Promise<AppBook | null> {
    return null;
  }
  async reviews(id: number): Promise<Review[]> {
    return [];
  }
  async like(id: number): Promise<number> {
    return 0;
  }
  async add(book: NewBook): Promise<AppBook | string[]> {
    return [];
  }
}

export async function listPage(books: Book[]): Promise<string> {
  const cx = new Cx();
  cx.provide(api, new Given(books));
  return await pageText(<App />, cx);
}

export async function listAsLowered(books: Book[], second: boolean): Promise<string> {
  return await listLowered(books, new Given(books), second);
}

/** The same page by hand. */
export function listByHand(books: Book[]): string {
  const b = new StringBuilder(4096);
  b.append("<header><strong>Books on Velt</strong><nav><a href=\"/books\">Books</a><a href=\"/books/new\">Add a book</a></nav><span class=\"liked\">Likes this visit: 0</span></header><main><section><h1>Books</h1><p><input class=\"filter\" placeholder=\"Filter by title or author\" value=\"\"><span class=\"count\">");
  b.appendNumber(books.length);
  b.append(" of ");
  b.appendNumber(books.length);
  b.append("</span></p><ul class=\"books\">");
  for (const book of books) {
    b.append("<li class=\"book\"><a href=\"/books/");
    b.appendNumber(book.id);
    b.append("\">");
    b.append(escapeHtml(book.title));
    b.append("</a><span class=\"author\">");
    b.append(escapeHtml(book.author));
    b.append(", ");
    b.appendNumber(book.year);
    b.append("</span><button class=\"like\">♥ ");
    b.appendNumber(book.likes);
    b.append("</button></li>");
  }
  b.append("</ul></section></main><script>__ui={data:{}}</script><script>Object.assign(__ui.data,{\"books\":");
  b.append(JSON.stringify(books).replaceAll("<", "\\u003c"));
  b.append("});</script>");
  return b.take();
}
