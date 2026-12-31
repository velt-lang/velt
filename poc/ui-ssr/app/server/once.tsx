import { Cx } from "ui/render";
import { pageResponse } from "ui/render";
import { api, type Api, type Book, type NewBook, type Review } from "../src/api";
import { App } from "../src/App";

class Mem implements Api {
  async books(): Promise<Book[]> {
    return [{ id: 1, title: "Solaris <b>", author: "Lem", year: 1961, likes: 2 }];
  }
  async book(id: number): Promise<Book | null> { return null; }
  async reviews(id: number): Promise<Review[]> { return []; }
  async like(id: number): Promise<number> { return 0; }
  async add(book: NewBook): Promise<Book | string[]> { return []; }
}

async function main() {
  const cx = new Cx();
  cx.provide(api, new Mem());
  const r = await pageResponse(<App />, cx, { head: "<title>", open: "</title>", close: "" });
  console.log(await r.text());
}
