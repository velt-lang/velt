import { component, type Child } from "ui";
import { router } from "./router";

/** A link that changes the page without loading it again. */
export function Link(props: { to: string; children: Child }) {
  return component((cx) => {
    const here = cx.use(router);
    return (
      <a
        href={props.to}
        onClick={(e) => {
          e.preventDefault();
          here.go(props.to);
        }}
      >
        {props.children}
      </a>
    );
  });
}

/** A box with a heading. What it holds comes from outside; the foot is optional. */
export function Card(props: { title: string; foot?: Child; children: Child }) {
  return (
    <article class="card">
      <h1>{props.title}</h1>
      {props.children}
      <footer>{props.foot}</footer>
    </article>
  );
}
