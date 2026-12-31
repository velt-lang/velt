// The server that is measured: /list is the app's list page with 100 books, /hand the same page
// by hand, /table sigx's table page; /test/… are pages whose data is the request's own.
// PORT and VELT_THREADS from the environment.
import { Await, component, type Element } from "ui";
import { Cx, pageResponse, pageText, shellOf } from "ui/render";
import { serve } from "velt/net/http/server";
import { App } from "app/App";
import { api, type Api, type Book as AppBook, type NewBook, type Review } from "app/api";
import { likes, Likes } from "app/likes";
import { router } from "app/router";
import { bookRows, tableRows, type Book, type TableRow } from "./data";
import { listByHand } from "./list";
import { Table } from "./pages";

class Data {
  books: Book[] = bookRows(100, 0);
  rows: TableRow[] = tableRows(1000);
}

class Given implements Api {
  private list: Book[];
  private wait: number;
  constructor(list: Book[], wait: number) {
    this.list = list;
    this.wait = wait;
  }
  async books(): Promise<AppBook[]> {
    if (this.wait > 0) {
      await sleep(this.wait as i64);
    }
    return this.list;
  }
  async book(id: number): Promise<AppBook | null> {
    return this.list[id % this.list.length];
  }
  async reviews(id: number): Promise<Review[]> {
    await sleep((1 + (id % 9)) as i64);
    return [{ who: `reader ${id}`, text: `about ${this.list[0].title}` }];
  }
  async like(id: number): Promise<number> {
    return 0;
  }
  async add(book: NewBook): Promise<AppBook | string[]> {
    return [];
  }
}

const page = "<!doctype html><html><head><title></title></head><body><div id=\"app\"><!--app--></div></body></html>";

/** Gives its number to what is below it: each level must see its own, before and after the level inside. */
function Nest({ level }: { level: number }): Element {
  return component((cx) => {
    const mine = new Likes();
    mine.count.value = level + cx.use(likes).count.value;
    cx.provide(likes, mine);
    return (
      <div>
        <Seen />
        {level > 0 ? <Nest level={level - 1} /> : null}
        <Seen />
      </div>
    );
  });
}

function Seen(): Element {
  return component((cx) => <i>{cx.use(likes).count}</i>);
}

/** Writes half of itself and fails. */
function Half({ n }: { n: number }): Element {
  return component((cx) => (
    <ul>
      <li>first half</li>
      <Broken n={n} />
    </ul>
  ));
}

function Broken({ n }: { n: number }): Element {
  return component((cx) => {
    if (n > 0) {
      throw new Error(`broken ${n}`);
    }
    return <li>second half</li>;
  });
}

/** What fails: the page itself, or content that was waited for, or late content. */
function Failing({ where }: { where: string }): Element {
  return component((cx) => {
    const data = cx.load("n", async () => 1);
    return (
      <main>
        <h1>Whole</h1>
        {where === "page" ? <Half n={1} /> : null}
        {where === "waited" ? <Await of={data}>{(n) => <Half n={n} />}</Await> : null}
        {where === "late" ? (
          <Await of={data} pending={<i>wait</i>} error={(m) => <b>{m}</b>}>
            {(n) => <Half n={n} />}
          </Await>
        ) : null}
        <footer>end</footer>
      </main>
    );
  });
}

async function main() {
  const data = shared(new Data());
  const shell = shared(shellOf(page));
  const server = await serve({ port: parseInt(process.env.PORT ?? "3000", 10) }, async (req): Promise<Response> => {
    const path = new URL(req.url).pathname;
    const cx = new Cx();
    if (path === "/list") {
      cx.provide(api, new Given(data.books, 0));
      return await pageResponse(<App />, cx, shell);
    }
    if (path === "/hand") {
      return new Response(`${shell.head}Books${shell.open}${listByHand(data.books)}${shell.close}`, {
        headers: { "content-type": "text/html; charset=utf-8" },
      });
    }
    if (path === "/table") {
      return await pageResponse(<Table rows={data.rows} />, cx, shell);
    }
    if (path.startsWith("/test/fails/")) {
      return await pageResponse(<Failing where={path.slice(12)} />, cx, shell);
    }
    const n = parseInt(path.slice(path.lastIndexOf("/") + 1), 10);
    const visit = new Likes();
    visit.count.value = n;
    cx.provide(likes, visit);
    cx.provide(api, new Given(bookRows(1 + (n % 40), n * 1000), n % 4));
    if (path.startsWith("/test/late/")) {
      cx.use(router).path.value = `/books/${n}`;
      return await pageResponse(<><App /><Nest level={n % 6} /></>, cx, shell);
    }
    return await pageResponse(<><Nest level={n % 6} /><App /><Seen /></>, cx, shell);
  });
  console.log(`listening on http://127.0.0.1:${server.port}`);
}
