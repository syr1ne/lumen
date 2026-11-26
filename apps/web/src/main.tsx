import { render } from "solid-js/web";
import { App } from "./App";
import { locale } from "./i18n";
import "./styles/base.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
document.documentElement.lang = locale();
render(() => <App />, root);
