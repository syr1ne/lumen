import { render } from "solid-js/web";
import { App, makeQueryClient } from "./App";
import { desktop } from "./api/desktop";
import { keys } from "./api/queries";
import { isDesktop } from "./api/transport";
import { installImageFallback } from "./features/media/media";
import { loadLocale, locale } from "./i18n";
import { applyAppearance } from "./lib/appearance";
import { seedFromDevice } from "./lib/offline/seed";
import { registerWorker } from "./lib/offline/worker";
import { applyTheme } from "./lib/prefs";
import { reloadOnStaleBuild } from "./lib/staleBuild";
// Self-hosted fonts (no third-party requests); each loads only the scripts a page uses.
import "@fontsource-variable/inter/wght.css";
import "@fontsource/geist-mono/500.css";
import "@fontsource/geist-mono/700.css";
import "./styles/base.css";
import "./styles/app.css";
import "./styles/highlights.css";
import "./styles/keyboard.css";
import "./styles/appearance.css";
import "./styles/library.css";
import "./styles/timeline.css";
import "./styles/accounts.css";
import "./styles/media.css";
import "./styles/discover.css";
import "./styles/reader.css";
import "./styles/reader-phone.css";
import "./styles/rules.css";
import "./styles/misc.css";
import "./styles/offline.css";
import "./styles/categories.css";
import "./styles/settings-phone.css";

// After an upgrade, a lazy chunk of the build this page started with is gone: reload once.
reloadOnStaleBuild();
const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
document.documentElement.lang = locale();
applyTheme();
applyAppearance();
installImageFallback();
// The page's language loads first (English is bundled); a failed load falls back to English.
// The last session and library saved on this device paint at once (then refresh).
const client = makeQueryClient();
// The desktop shell's state first: pictures through the shell need its key.
const shellState = isDesktop()
  ? desktop.state().then(
      (s) => client.setQueryData(keys.desktop, s),
      () => {},
    )
  : undefined;
void Promise.all([loadLocale(locale()).catch(() => {}), seedFromDevice(client), shellState]).then(() =>
  render(() => <App client={client} />, root),
);
// Offline reading and push (browsers only; not in the desktop app).
registerWorker();
