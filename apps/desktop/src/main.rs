//! The Lumen desktop shell. Phase 0 scaffold: one window showing the bundled
//! web client. The server connection (keychain token, `api_request`, SSE),
//! tray badge, deep links, auto-update and start at login arrive in Phase 3
//! (docs/ADR/0014-rebuild-architecture.md).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running the Lumen desktop app");
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    fn config() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    /// The UI is bundled: the shell never loads a remote page.
    #[test]
    fn ui_is_bundled_not_remote() {
        let c = config();
        assert_eq!(c["build"]["frontendDist"], "../web/dist");
        for w in c["app"]["windows"].as_array().unwrap() {
            assert!(
                w.get("url")
                    .is_none_or(|u| !u.as_str().unwrap().contains("://"))
            );
        }
    }

    #[test]
    fn csp_is_strict() {
        let c = config();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        assert!(csp.contains("default-src 'self'"));
        assert!(csp.contains("script-src 'self'"));
        assert!(!csp.contains("unsafe-eval"));
    }
}
