// For a page and a server: its component and its tags come from one import, and nothing in it is of one alone.
import { trimmed } from "velvet/core";
import { component, type UiEvent } from "velvet/web";

export const Link = component<{ to: string; label: string }>(({ props, signal }) => {
  const seen = signal(false);
  const name = signal("");
  return () => (
    <a href={props.to} class={seen.value ? "seen" : undefined} onClick={(e: UiEvent) => { e.preventDefault(); seen.value = true; }}>
      {props.label} <input model={trimmed(name)} />
    </a>
  );
});

// @ts-expect-error: the page's root isn't in a context for both
export const Wrong = component(({ root }) => () => <p>{root}</p>);
