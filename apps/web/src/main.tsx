import { render } from "solid-js/web";
import { App } from "./App";
import { locale } from "./i18n";
import { applyAppearance } from "./lib/appearance";
import { applyTheme } from "./lib/prefs";
// Self-hosted fonts (no third-party requests); each loads only the scripts a page uses.
import "@fontsource-variable/inter/wght.css";
import "@fontsource/geist-mono/500.css";
import "@fontsource/geist-mono/700.css";
import "./styles/base.css";
import "./styles/app.css";
import "./styles/keyboard.css";
import "./styles/appearance.css";
import "./styles/library.css";
import "./styles/timeline.css";
import "./styles/accounts.css";
import "./styles/media.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
document.documentElement.lang = locale();
applyTheme();
applyAppearance();
render(() => <App />, root);
