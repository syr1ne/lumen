import { render } from "solid-js/web";
import { App } from "./App";
import { locale } from "./i18n";
import { applyTheme } from "./lib/prefs";
import "./styles/base.css";
import "./styles/app.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
document.documentElement.lang = locale();
applyTheme();
render(() => <App />, root);
