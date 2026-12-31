export interface Book {
  id: number;
  title: string;
  author: string;
  year: number;
  likes: number;
}

export interface Review {
  who: string;
  text: string;
}

export interface NewBook {
  title: string;
  author: string;
  year: string;
}

/** What the pages ask of the server. The server gives its own; the browser's goes over HTTP. */
export interface Api {
  books(): Promise<Book[]>;
  book(id: number): Promise<Book | null>;
  reviews(id: number): Promise<Review[]>;
  like(id: number): Promise<number>;
  add(book: NewBook): Promise<Book | string[]>;
}

class HttpApi implements Api {
  async books(): Promise<Book[]> {
    return (await (await fetch("/api/books")).json()) as Book[];
  }
  async book(id: number): Promise<Book | null> {
    return (await (await fetch(`/api/books/${id}`)).json()) as Book | null;
  }
  async reviews(id: number): Promise<Review[]> {
    return (await (await fetch(`/api/books/${id}/reviews`)).json()) as Review[];
  }
  async like(id: number): Promise<number> {
    return (await (await fetch(`/api/books/${id}/like`, { method: "POST" })).json()) as number;
  }
  async add(book: NewBook): Promise<Book | string[]> {
    const answer = await fetch("/api/books", { method: "POST", body: JSON.stringify(book) });
    return answer.ok ? ((await answer.json()) as Book) : ((await answer.json()) as string[]);
  }
}

export function api(): Api {
  return new HttpApi();
}
