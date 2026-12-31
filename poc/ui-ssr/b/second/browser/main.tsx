import { component, hydrate } from "ui";
import { Page } from "../src/pages";

hydrate(component(() => () => <Page path={location.pathname} />), document.getElementById("app")!);
