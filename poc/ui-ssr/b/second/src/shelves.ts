/** Lists of books by name. The server gives its own; the browser's goes over HTTP. */
export interface Shelves {
  read(name: string): Promise<string[]>;
}

class HttpShelves implements Shelves {
  async read(name: string): Promise<string[]> {
    return (await (await fetch(`/api/${name}`)).json()) as string[];
  }
}

export function shelves(): Shelves {
  return new HttpShelves();
}
