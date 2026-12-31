import { component } from "ui";
import { Dialogs } from "./Dialogs";
import { Inputs } from "./Inputs";
import { Loads } from "./Loads";
import { Nested } from "./Nested";
import { Shared } from "./Shared";
import { Slots } from "./Slots";

export const Page = component<{ path: string }>((props) => () => (
  <>
    <nav>
      <a href="/slots">Slots</a> <a href="/nested">Nested</a> <a href="/inputs">Inputs</a> <a href="/dialogs">Dialogs</a> <a href="/shared">Shared</a> <a href="/loads">Loads</a>
    </nav>
    {props.path === "/slots" && <Slots />}
    {props.path === "/nested" && <Nested />}
    {props.path === "/inputs" && <Inputs />}
    {props.path === "/dialogs" && <Dialogs />}
    {props.path === "/shared" && <Shared />}
    {props.path === "/loads" && <Loads />}
  </>
));
