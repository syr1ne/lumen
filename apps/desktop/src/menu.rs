//! The native app menu (ported from legacy `crates/desktop/src/menu.rs`):
//! the menu bar on macOS, a menu in the window on Windows and Linux.
//!
//! Most items run one of the page's commands (the web command registry,
//! `apps/web/src/features/commands/registry.ts`): the shell emits
//! `lumen://command` with the command's id and the page runs it. The rest
//! (reload, always on top, update check, website, quit) the shell does
//! itself. Texts come from the page in its language (`set_menu_labels`),
//! like the tray's; until then they are English.

use std::collections::HashMap;

use serde::Serialize;
use tauri::{
    AppHandle, Runtime,
    menu::{AboutMetadata, CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
};

/// The project's website (Help menu, About panel).
pub const WEBSITE: &str = env!("CARGO_PKG_REPOSITORY");

/// The page commands the menu sends. Registry ids, plus `desktop.*` ones
/// that only the desktop app has (the page's listener knows both).
pub const PAGE_COMMANDS: &[&str] = &[
    "app.settings",
    "app.account",
    "desktop.switch_server",
    "app.add",
    "app.discover",
    "app.refresh_all",
    "app.data",
    "app.palette",
    "app.help",
];

/// What the shell does itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellAction {
    Reload,
    AlwaysOnTop,
    CheckUpdates,
    Website,
    Quit,
}

impl ShellAction {
    const ALL: [Self; 5] = [
        Self::Reload,
        Self::AlwaysOnTop,
        Self::CheckUpdates,
        Self::Website,
        Self::Quit,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Reload => "shell:reload",
            Self::AlwaysOnTop => "shell:always_on_top",
            Self::CheckUpdates => "shell:check_updates",
            Self::Website => "shell:website",
            Self::Quit => "shell:quit",
        }
    }
}

/// What a menu item asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Emit `lumen://command` with this id.
    Page(&'static str),
    Shell(ShellAction),
}

/// Reads a clicked item's id. Ids that aren't ours (the tray's) give `None`.
pub fn action_for(id: &str) -> Option<Action> {
    if let Some(cmd) = id.strip_prefix("cmd:") {
        return PAGE_COMMANDS
            .iter()
            .find(|c| **c == cmd)
            .map(|c| Action::Page(c));
    }
    ShellAction::ALL
        .into_iter()
        .find(|a| a.id() == id)
        .map(Action::Shell)
}

/// `lumen://command`'s payload.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CommandPayload {
    pub id: &'static str,
}

/// Items the system provides (their behaviour is built in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    CloseWindow,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Fullscreen,
    Minimize,
    Maximize,
    BringAllToFront,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// `label` is a label key; `accel` a Tauri accelerator.
    Action {
        action: Action,
        label: &'static str,
        accel: Option<&'static str>,
    },
    Check {
        action: ShellAction,
        label: &'static str,
        checked: bool,
    },
    System(System, &'static str),
    Separator,
}

/// What macOS gives special treatment (the window list, Help's search).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    Window,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmenuSpec {
    /// A label key, or `None` for the app menu (always "Lumen").
    pub label: Option<&'static str>,
    pub role: Role,
    pub items: Vec<Item>,
}

/// The shell's state the menu shows.
#[derive(Debug, Clone, Copy)]
pub struct MenuState {
    pub mac: bool,
    /// The updater is compiled in.
    pub updater: bool,
    pub always_on_top: bool,
}

fn page(cmd: &'static str, label: &'static str, accel: Option<&'static str>) -> Item {
    debug_assert!(PAGE_COMMANDS.contains(&cmd));
    Item::Action {
        action: Action::Page(cmd),
        label,
        accel,
    }
}

fn shell(action: ShellAction, label: &'static str, accel: Option<&'static str>) -> Item {
    Item::Action {
        action: Action::Shell(action),
        label,
        accel,
    }
}

/// The whole menu, as data (built into a real one by [`build`]).
pub fn spec(s: MenuState) -> Vec<SubmenuSpec> {
    use Item::{Separator as Sep, System as Sys};
    let mut app = vec![
        Sys(System::About, "about"),
        Sep,
        page("app.settings", "settings", Some("CmdOrCtrl+,")),
        page("app.account", "account", None),
        page("desktop.switch_server", "switch_server", None),
    ];
    if s.updater {
        app.push(shell(ShellAction::CheckUpdates, "check_updates", None));
    }
    app.push(Sep);
    if s.mac {
        app.extend([
            Sys(System::Services, "services"),
            Sep,
            Sys(System::Hide, "hide"),
            Sys(System::HideOthers, "hide_others"),
            Sys(System::ShowAll, "show_all"),
            Sep,
        ]);
    }
    app.push(shell(ShellAction::Quit, "quit", Some("CmdOrCtrl+Q")));

    let file = vec![
        page("app.add", "add_feed", Some("CmdOrCtrl+N")),
        page("app.discover", "discover", None),
        page("app.refresh_all", "refresh_all", Some("CmdOrCtrl+Shift+R")),
        Sep,
        page("app.data", "import_export", None),
        Sep,
        Sys(System::CloseWindow, "close_window"),
    ];

    // On Windows and Linux the web view handles the editing keys itself; a
    // menu item there would take Ctrl+C and the like away from it.
    let mut edit = vec![];
    if s.mac {
        edit.extend([
            Sys(System::Undo, "undo"),
            Sys(System::Redo, "redo"),
            Sep,
            Sys(System::Cut, "cut"),
            Sys(System::Copy, "copy"),
            Sys(System::Paste, "paste"),
            Sys(System::SelectAll, "select_all"),
            Sep,
        ]);
    }
    edit.push(page("app.palette", "palette", None));

    let mut view = vec![shell(
        ShellAction::Reload,
        "reload",
        Some("CmdOrCtrl+Alt+R"),
    )];
    if s.mac {
        view.extend([Sep, Sys(System::Fullscreen, "fullscreen")]);
    }

    let mut window = vec![
        Sys(System::Minimize, "minimize"),
        Sys(System::Maximize, if s.mac { "zoom" } else { "maximize" }),
        Sep,
        Item::Check {
            action: ShellAction::AlwaysOnTop,
            label: "always_on_top",
            checked: s.always_on_top,
        },
    ];
    if s.mac {
        window.extend([Sep, Sys(System::BringAllToFront, "bring_all_to_front")]);
    }

    let help = vec![
        page("app.help", "shortcuts", None),
        shell(ShellAction::Website, "website", None),
    ];

    let sub = |label, role, items| SubmenuSpec { label, role, items };
    vec![
        sub(None, Role::Plain, app),
        sub(Some("file"), Role::Plain, file),
        sub(Some("edit"), Role::Plain, edit),
        sub(Some("view"), Role::Plain, view),
        sub(Some("window"), Role::Window, window),
        sub(Some("help"), Role::Help, help),
    ]
}

/// Every label key with its English text (the page's `shell.*` strings in
/// `apps/web/locales/en.json` match; a test checks).
pub const DEFAULT_LABELS: &[(&str, &str)] = &[
    ("about", "About Lumen"),
    ("account", "Account…"),
    ("add_feed", "Add Feed…"),
    ("always_on_top", "Always on Top"),
    ("bring_all_to_front", "Bring All to Front"),
    ("check_updates", "Check for Updates…"),
    ("close_window", "Close Window"),
    ("copy", "Copy"),
    ("cut", "Cut"),
    ("discover", "Discover…"),
    ("edit", "Edit"),
    ("file", "File"),
    ("fullscreen", "Full Screen"),
    ("help", "Help"),
    ("hide", "Hide Lumen"),
    ("hide_others", "Hide Others"),
    ("import_export", "Import or Export OPML…"),
    ("maximize", "Maximize"),
    ("minimize", "Minimize"),
    ("palette", "Command Palette…"),
    ("paste", "Paste"),
    ("quit", "Quit Lumen"),
    ("redo", "Redo"),
    ("refresh_all", "Refresh All Feeds"),
    ("reload", "Reload"),
    ("select_all", "Select All"),
    ("services", "Services"),
    ("settings", "Settings…"),
    ("show_all", "Show All"),
    ("shortcuts", "Keyboard Shortcuts"),
    ("switch_server", "Switch Server…"),
    ("undo", "Undo"),
    ("untitled", "New entry"),
    ("view", "View"),
    ("website", "Lumen on GitHub"),
    ("window", "Window"),
    ("zoom", "Zoom"),
];

/// The menu's (and notifications') texts: the page's, else English.
#[derive(Debug, Clone, Default)]
pub struct Labels(HashMap<String, String>);

/// Longest label kept (a page bug can't make a menu item a page long).
const MAX_LABEL: usize = 80;

impl Labels {
    /// Keeps only known keys with a non-empty text, shortened if needed.
    pub fn from_page(map: HashMap<String, String>) -> Self {
        Self(
            map.into_iter()
                .filter(|(k, _)| DEFAULT_LABELS.iter().any(|(d, _)| d == k))
                .filter_map(|(k, v)| {
                    let v: String = v
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(MAX_LABEL)
                        .collect();
                    let v = v.trim().to_owned();
                    (!v.is_empty()).then_some((k, v))
                })
                .collect(),
        )
    }

    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.0.get(key).map(String::as_str).unwrap_or_else(|| {
            DEFAULT_LABELS
                .iter()
                .find(|(k, _)| *k == key)
                .map_or(key, |(_, v)| v)
        })
    }
}

fn system_item<R: Runtime>(
    app: &AppHandle<R>,
    kind: System,
    text: &str,
) -> tauri::Result<PredefinedMenuItem<R>> {
    let t = Some(text);
    match kind {
        System::About => PredefinedMenuItem::about(
            app,
            t,
            Some(AboutMetadata {
                name: Some("Lumen".into()),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                website: Some(WEBSITE.into()),
                license: Some(env!("CARGO_PKG_LICENSE").into()),
                ..Default::default()
            }),
        ),
        System::Services => PredefinedMenuItem::services(app, t),
        System::Hide => PredefinedMenuItem::hide(app, t),
        System::HideOthers => PredefinedMenuItem::hide_others(app, t),
        System::ShowAll => PredefinedMenuItem::show_all(app, t),
        System::CloseWindow => PredefinedMenuItem::close_window(app, t),
        System::Undo => PredefinedMenuItem::undo(app, t),
        System::Redo => PredefinedMenuItem::redo(app, t),
        System::Cut => PredefinedMenuItem::cut(app, t),
        System::Copy => PredefinedMenuItem::copy(app, t),
        System::Paste => PredefinedMenuItem::paste(app, t),
        System::SelectAll => PredefinedMenuItem::select_all(app, t),
        System::Fullscreen => PredefinedMenuItem::fullscreen(app, t),
        System::Minimize => PredefinedMenuItem::minimize(app, t),
        System::Maximize => PredefinedMenuItem::maximize(app, t),
        System::BringAllToFront => PredefinedMenuItem::bring_all_to_front(app, t),
    }
}

fn item_id(action: Action) -> String {
    match action {
        Action::Page(cmd) => format!("cmd:{cmd}"),
        Action::Shell(a) => a.id().to_owned(),
    }
}

/// Builds the menu from its spec.
pub fn build<R: Runtime>(
    app: &AppHandle<R>,
    spec: &[SubmenuSpec],
    labels: &Labels,
) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for sub in spec {
        let title = sub.label.map_or("Lumen", |k| labels.get(k));
        let submenu = Submenu::new(app, title, true)?;
        for item in &sub.items {
            match item {
                Item::Action {
                    action,
                    label,
                    accel,
                } => submenu.append(&MenuItem::with_id(
                    app,
                    item_id(*action),
                    labels.get(label),
                    true,
                    *accel,
                )?)?,
                Item::Check {
                    action,
                    label,
                    checked,
                } => submenu.append(&CheckMenuItem::with_id(
                    app,
                    action.id(),
                    labels.get(label),
                    true,
                    *checked,
                    None::<&str>,
                )?)?,
                Item::System(kind, label) => {
                    submenu.append(&system_item(app, *kind, labels.get(label))?)?;
                }
                Item::Separator => submenu.append(&PredefinedMenuItem::separator(app)?)?,
            }
        }
        #[cfg(target_os = "macos")]
        match sub.role {
            Role::Window => submenu.set_as_windows_menu_for_nsapp()?,
            Role::Help => submenu.set_as_help_menu_for_nsapp()?,
            Role::Plain => {}
        }
        menu.append(&submenu)?;
    }
    Ok(menu)
}

/// The id of the "Always on Top" item (to update its check mark).
pub fn always_on_top_id() -> &'static str {
    ShellAction::AlwaysOnTop.id()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_items(spec: &[SubmenuSpec]) -> Vec<&Item> {
        spec.iter().flat_map(|s| s.items.iter()).collect()
    }

    fn mac() -> MenuState {
        MenuState {
            mac: true,
            updater: true,
            always_on_top: false,
        }
    }

    fn accel_of(spec: &[SubmenuSpec], want: Action) -> Option<&'static str> {
        all_items(spec).into_iter().find_map(|i| match i {
            Item::Action { action, accel, .. } if *action == want => Some(accel.unwrap_or("")),
            _ => None,
        })
    }

    #[test]
    fn the_menu_has_the_legacy_items_and_keys() {
        let s = spec(mac());
        let titles: Vec<_> = s.iter().map(|m| m.label).collect();
        assert_eq!(
            titles,
            [
                None,
                Some("file"),
                Some("edit"),
                Some("view"),
                Some("window"),
                Some("help")
            ]
        );
        assert_eq!(
            accel_of(&s, Action::Page("app.settings")),
            Some("CmdOrCtrl+,")
        );
        assert_eq!(accel_of(&s, Action::Page("app.add")), Some("CmdOrCtrl+N"));
        assert_eq!(
            accel_of(&s, Action::Page("app.refresh_all")),
            Some("CmdOrCtrl+Shift+R")
        );
        assert_eq!(
            accel_of(&s, Action::Shell(ShellAction::Reload)),
            Some("CmdOrCtrl+Alt+R")
        );
        assert_eq!(
            accel_of(&s, Action::Shell(ShellAction::Quit)),
            Some("CmdOrCtrl+Q")
        );
        assert_eq!(accel_of(&s, Action::Page("app.discover")), Some(""));
        assert_eq!(s[4].role, Role::Window);
        assert_eq!(s[5].role, Role::Help);
        // Every page command the menu knows is in the menu, and only those.
        let mut sent: Vec<_> = all_items(&s)
            .into_iter()
            .filter_map(|i| match i {
                Item::Action {
                    action: Action::Page(c),
                    ..
                } => Some(*c),
                _ => None,
            })
            .collect();
        let mut known = PAGE_COMMANDS.to_vec();
        sent.sort_unstable();
        known.sort_unstable();
        assert_eq!(sent, known);
    }

    #[test]
    fn update_check_only_with_the_updater() {
        let has = |s: &[SubmenuSpec]| {
            all_items(s).into_iter().any(|i| {
                matches!(
                    i,
                    Item::Action {
                        action: Action::Shell(ShellAction::CheckUpdates),
                        ..
                    }
                )
            })
        };
        assert!(has(&spec(mac())));
        assert!(!has(&spec(MenuState {
            updater: false,
            ..mac()
        })));
    }

    #[test]
    fn windows_and_linux_leave_editing_keys_to_the_web_view() {
        let s = spec(MenuState {
            mac: false,
            ..mac()
        });
        let systems: Vec<_> = all_items(&s)
            .into_iter()
            .filter_map(|i| match i {
                Item::System(k, _) => Some(*k),
                _ => None,
            })
            .collect();
        for gone in [
            System::Copy,
            System::Paste,
            System::Cut,
            System::Undo,
            System::Services,
            System::HideOthers,
            System::Fullscreen,
        ] {
            assert!(!systems.contains(&gone), "{gone:?}");
        }
        // The palette is still there, and "Maximize" isn't called "Zoom".
        assert!(s[2].items.iter().any(|i| matches!(
            i,
            Item::Action {
                action: Action::Page("app.palette"),
                ..
            }
        )));
        assert!(
            s[4].items
                .contains(&Item::System(System::Maximize, "maximize"))
        );
    }

    #[test]
    fn always_on_top_shows_its_state() {
        let checked = |on| {
            spec(MenuState {
                always_on_top: on,
                ..mac()
            })[4]
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Check { checked, .. } => Some(*checked),
                    _ => None,
                })
                .unwrap()
        };
        assert!(checked(true));
        assert!(!checked(false));
    }

    #[test]
    fn item_ids_round_trip() {
        for state in [
            mac(),
            MenuState {
                mac: false,
                ..mac()
            },
        ] {
            for item in all_items(&spec(state)) {
                match item {
                    Item::Action { action, .. } => {
                        assert_eq!(action_for(&item_id(*action)), Some(*action));
                    }
                    Item::Check { action, .. } => {
                        assert_eq!(action_for(action.id()), Some(Action::Shell(*action)));
                    }
                    _ => {}
                }
            }
        }
        // Anything else is ignored (the tray's ids, unknown commands).
        assert_eq!(action_for("tray:open"), None);
        assert_eq!(action_for("cmd:app.sign_out"), None);
        assert_eq!(action_for("cmd:"), None);
        assert_eq!(action_for("shell:rm"), None);
    }

    #[test]
    fn command_events_carry_the_id() {
        let json = serde_json::to_value(CommandPayload { id: "app.add" }).unwrap();
        assert_eq!(json, serde_json::json!({"id": "app.add"}));
    }

    #[test]
    fn labels_come_from_the_page_with_english_fallbacks() {
        let l = Labels::default();
        assert_eq!(l.get("add_feed"), "Add Feed…");
        let l = Labels::from_page(HashMap::from([
            ("add_feed".into(), "添加订阅…".into()),
            ("quit".into(), "  ".into()),
            ("evil".into(), "x".into()),
            ("file".into(), format!("F\u{7}{}", "x".repeat(200))),
        ]));
        assert_eq!(l.get("add_feed"), "添加订阅…");
        assert_eq!(l.get("quit"), "Quit Lumen");
        assert_eq!(l.get("evil"), "evil");
        assert_eq!(l.get("file").chars().count(), MAX_LABEL);
        assert!(!l.get("file").contains('\u{7}'));
    }

    #[test]
    fn every_label_has_an_english_default() {
        for state in [
            mac(),
            MenuState {
                mac: false,
                ..mac()
            },
        ] {
            for sub in spec(state) {
                let mut keys: Vec<&str> = sub.label.into_iter().collect();
                for item in &sub.items {
                    match item {
                        Item::Action { label, .. }
                        | Item::Check { label, .. }
                        | Item::System(_, label) => keys.push(label),
                        Item::Separator => {}
                    }
                }
                for k in keys {
                    assert!(DEFAULT_LABELS.iter().any(|(d, _)| *d == k), "{k}");
                }
            }
        }
    }

    /// The page sends `shell.<key>` from its locales; the English ones must
    /// match the defaults here, and every key must exist there.
    #[test]
    fn defaults_match_the_web_locales() {
        let en: HashMap<String, String> =
            serde_json::from_str(include_str!("../../web/locales/en.json")).unwrap();
        for (key, text) in DEFAULT_LABELS {
            assert_eq!(
                en.get(&format!("shell.{key}")).map(String::as_str),
                Some(*text),
                "shell.{key}"
            );
        }
        let shell_keys = en.keys().filter(|k| k.starts_with("shell.")).count();
        assert_eq!(shell_keys, DEFAULT_LABELS.len());
    }
}
