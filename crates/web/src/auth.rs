//! Accounts in the UI (ADR 0009): the sign-in / setup screen, Settings ›
//! Account, and Settings › Users for admins.

use leptos::{prelude::*, task::spawn_local};
use lumen_types::*;

use crate::{api, i18n::t, state::app, tf, util::relative_time};

/// The signed-in user, provided once sign-in succeeded.
#[derive(Clone, Copy)]
pub struct Session {
    pub user: RwSignal<User>,
}

pub fn session() -> Session {
    expect_context::<Session>()
}

pub fn is_admin() -> bool {
    use_context::<Session>().is_some_and(|s| s.user.with(|u| u.admin))
}

/// Sign out here and go back to the sign-in screen.
pub fn sign_out() {
    crate::offline::clear_account_data();
    spawn_local(async move {
        let _ = api::logout().await;
        let _ = window().location().reload();
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Setup,
    Login,
    Signup,
}

/// Shown instead of the app until someone signs in: creates the first
/// account on a fresh install, otherwise signs in (or signs up when an
/// admin opened sign-up).
#[component]
pub fn AuthScreen(status: AuthStatus, on_signed_in: Callback<User>) -> impl IntoView {
    let mode = RwSignal::new(if status.setup_needed {
        Mode::Setup
    } else {
        Mode::Login
    });
    let signup_open = status.signup_open && !status.setup_needed;
    let email = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let confirm = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let m = mode.get_untracked();
        if m != Mode::Login && password.get_untracked() != confirm.get_untracked() {
            error.set(Some(t("The passwords don't match.")));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let account = NewAccount {
                email: email.get_untracked(),
                name: name.get_untracked(),
                password: password.get_untracked(),
            };
            let r = match m {
                Mode::Setup => api::setup(&account).await,
                Mode::Signup => api::signup(&account).await,
                Mode::Login => {
                    api::login(&LoginRequest {
                        email: account.email,
                        password: account.password,
                    })
                    .await
                }
            };
            busy.set(false);
            match r {
                Ok(user) => on_signed_in.run(user),
                Err(e) => error.set(Some(if e.status == 401 {
                    t("That email and password don't match an account.")
                } else {
                    e.message
                })),
            }
        });
    };

    let title = move || match mode.get() {
        Mode::Setup => t("Welcome to Lumen"),
        Mode::Login => t("Sign in to Lumen"),
        Mode::Signup => t("Create an account"),
    };
    let new_account = move || mode.get() != Mode::Login;
    view! {
        <main class="auth">
            <form class="auth-card" on:submit=submit>
                <div class="auth-brand"><span class="brand-mark" aria-hidden="true"></span>"Lumen"</div>
                <h1>{title}</h1>
                <Show when=move || mode.get() == Mode::Setup>
                    <p class="muted">{t("Create the first account. It becomes the admin, and any feeds already on this server become yours.")}</p>
                </Show>
                <label class="auth-field">
                    <span>{t("Email")}</span>
                    <input type="email" name="email" autocomplete="username" required autofocus
                        prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
                </label>
                <Show when=new_account>
                    <label class="auth-field">
                        <span>{t("Name")}" "<small class="muted">{t("(optional)")}</small></span>
                        <input type="text" name="name" autocomplete="name"
                            prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
                    </label>
                </Show>
                <label class="auth-field">
                    <span>{t("Password")}</span>
                    <input type="password" name="password" required
                        minlength=move || if new_account() { PASSWORD_MIN.to_string() } else { "1".into() }
                        autocomplete=move || if new_account() { "new-password" } else { "current-password" }
                        prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev)) />
                </label>
                <Show when=new_account>
                    <label class="auth-field">
                        <span>{t("Password again")}</span>
                        <input type="password" name="confirm" required autocomplete="new-password"
                            prop:value=move || confirm.get() on:input=move |ev| confirm.set(event_target_value(&ev)) />
                        <small class="muted">{tf!("At least {n} characters.", n = PASSWORD_MIN)}</small>
                    </label>
                </Show>
                {move || error.get().map(|e| view! { <p class="auth-error" role="alert">{e}</p> })}
                <button class="button primary auth-submit" type="submit" disabled=move || busy.get()>
                    {move || match (mode.get(), busy.get()) {
                        (_, true) => t("One moment…"),
                        (Mode::Login, _) => t("Sign in"),
                        _ => t("Create account"),
                    }}
                </button>
                {signup_open.then(|| view! {
                    <p class="auth-switch">
                        {move || if mode.get() == Mode::Login {
                            view! { {t("No account yet?")}" " <button type="button" class="link" on:click=move |_| { error.set(None); mode.set(Mode::Signup) }>{t("Create one")}</button> }.into_any()
                        } else {
                            view! { {t("Have an account?")}" " <button type="button" class="link" on:click=move |_| { error.set(None); mode.set(Mode::Login) }>{t("Sign in")}</button> }.into_any()
                        }}
                    </p>
                })}
                <Show when=move || mode.get() == Mode::Login>
                    <p class="auth-note muted">{t("Forgot your password? An admin can set a new one in Settings › Users.")}</p>
                </Show>
            </form>
        </main>
    }
}

fn describe(s: &SessionInfo) -> String {
    match s.kind {
        TokenKind::Token => tf!("API token “{name}”", name = s.name),
        TokenKind::Browser => {
            let ua = s.user_agent.as_deref().unwrap_or("");
            let browser = ["Edg/", "Firefox/", "Chrome/", "Safari/"]
                .into_iter()
                .find(|b| ua.contains(b))
                .map(|b| match b {
                    "Edg/" => "Edge",
                    "Firefox/" => "Firefox",
                    "Chrome/" => "Chrome",
                    _ => "Safari",
                })
                .map(str::to_string)
                .unwrap_or_else(|| t("Browser"));
            let os = [
                ("Mac OS", "macOS"),
                ("Windows", "Windows"),
                ("Android", "Android"),
                ("iPhone", "iOS"),
                ("iPad", "iPadOS"),
                ("Linux", "Linux"),
            ]
            .into_iter()
            .find(|(k, _)| ua.contains(k))
            .map(|(_, os)| tf!("{browser} on {os}", browser = browser, os = os));
            os.unwrap_or(browser)
        }
    }
}

/// Settings › Account: profile, password, sessions and API tokens.
#[component]
pub fn AccountTab() -> impl IntoView {
    let app = app();
    let me = session().user;
    let name = RwSignal::new(me.get_untracked().name);
    let email = RwSignal::new(me.get_untracked().email);
    let email_pw = RwSignal::new(String::new());
    let current = RwSignal::new(String::new());
    let new_pw = RwSignal::new(String::new());
    let sessions: RwSignal<Vec<SessionInfo>> = RwSignal::new(vec![]);
    let token_name = RwSignal::new(String::new());
    let new_token = RwSignal::new(None::<String>);
    let delete_pw = RwSignal::new(String::new());
    let confirm_delete = RwSignal::new(false);

    let load_sessions = move || {
        spawn_local(async move {
            if let Ok(s) = api::sessions().await {
                sessions.set(s);
            }
        })
    };
    load_sessions();

    let email_changed =
        move || email.with(|e| e.trim().to_lowercase()) != me.with(|u| u.email.to_lowercase());
    let save_profile = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let p = ProfilePatch {
            name: Some(name.get_untracked()),
            email: email_changed().then(|| email.get_untracked()),
            password: email_changed().then(|| email_pw.get_untracked()),
        };
        spawn_local(async move {
            match api::update_account(&p).await {
                Ok(u) => {
                    email.set(u.email.clone());
                    me.set(u);
                    email_pw.set(String::new());
                    app.toast(t("Saved"));
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let change_password = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let p = PasswordChange {
            current: current.get_untracked(),
            new: new_pw.get_untracked(),
        };
        spawn_local(async move {
            match api::change_password(&p).await {
                Ok(()) => {
                    current.set(String::new());
                    new_pw.set(String::new());
                    app.toast(t("Password changed; your other sessions were signed out"));
                    load_sessions();
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let create_token = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let n = token_name.get_untracked();
        spawn_local(async move {
            match api::create_token(&n).await {
                Ok(t) => {
                    new_token.set(Some(t.token));
                    token_name.set(String::new());
                    load_sessions();
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let end = move |id: i64| {
        spawn_local(async move {
            match api::end_session(id).await {
                Ok(()) => load_sessions(),
                Err(e) => app.error(e.message),
            }
        });
    };
    let delete_account = move |_| {
        let pw = delete_pw.get_untracked();
        spawn_local(async move {
            match api::delete_account(&pw).await {
                Ok(()) => {
                    let _ = window().location().reload();
                }
                Err(e) => app.error(e.message),
            }
        });
    };

    view! {
        <form class="settings-section" on:submit=save_profile>
            <h3>{t("Profile")}</h3>
            <label class="setting">
                <span class="setting-text"><span>{t("Name")}</span></span>
                <input type="text" autocomplete="name" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
            </label>
            <label class="setting">
                <span class="setting-text"><span>{t("Email")}</span><small>{t("You sign in with it.")}</small></span>
                <input type="email" autocomplete="username" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
            </label>
            <Show when=email_changed>
                <label class="setting">
                    <span class="setting-text"><span>{t("Your password")}</span><small>{t("Needed to change the email.")}</small></span>
                    <input type="password" autocomplete="current-password" prop:value=move || email_pw.get() on:input=move |ev| email_pw.set(event_target_value(&ev)) />
                </label>
            </Show>
            <div class="row-buttons account-actions">
                <button class="button primary" type="submit">{t("Save")}</button>
                <button class="button" type="button" on:click=move |_| sign_out()>{t("Sign out")}</button>
            </div>
        </form>
        <form class="settings-section" on:submit=change_password>
            <h3>{t("Password")}</h3>
            // Lets password managers match the change to this account.
            <input type="email" class="visually-hidden" autocomplete="username" tabindex="-1" aria-hidden="true" prop:value=move || me.with(|u| u.email.clone()) readonly />
            <label class="setting">
                <span class="setting-text"><span>{t("Current password")}</span></span>
                <input type="password" autocomplete="current-password" required prop:value=move || current.get() on:input=move |ev| current.set(event_target_value(&ev)) />
            </label>
            <label class="setting">
                <span class="setting-text"><span>{t("New password")}</span><small>{tf!("At least {n} characters. Your other sessions are signed out.", n = PASSWORD_MIN)}</small></span>
                <input type="password" autocomplete="new-password" required minlength=PASSWORD_MIN.to_string() prop:value=move || new_pw.get() on:input=move |ev| new_pw.set(event_target_value(&ev)) />
            </label>
            <button class="button" type="submit">{t("Change password")}</button>
        </form>
        <section class="settings-section">
            <h3>{t("Sessions and API tokens")}</h3>
            <p class="muted small">{t("Everywhere you're signed in. API tokens let the desktop app and scripts use Lumen (send them as “Authorization: Bearer …”).")}</p>
            <ul class="health sessions" role="list">
                <For each=move || sessions.get() key=|s| s.id children=move |s| {
                    let id = s.id;
                    let current = s.current;
                    view! {
                        <li>
                            <div>
                                <strong>{describe(&s)}{current.then(|| view! { <span class="pill">{t("This session")}</span> })}</strong>
                                <small class="muted">{tf!("Last used {used} · created {created}", used = relative_time(s.last_used_at), created = relative_time(s.created_at))}</small>
                            </div>
                            {(!current).then(|| view! {
                                <button class="button" on:click=move |_| end(id)>
                                    {if s.kind == TokenKind::Token { t("Revoke") } else { t("Sign out") }}
                                </button>
                            })}
                        </li>
                    }
                } />
            </ul>
            <form class="token-form" on:submit=create_token>
                <input type="text" placeholder=t("Token name, e.g. “Laptop script”") aria-label=t("New token name") required
                    prop:value=move || token_name.get() on:input=move |ev| token_name.set(event_target_value(&ev)) />
                <button class="button" type="submit">{t("Create token")}</button>
            </form>
            {move || new_token.get().map(|token| view! {
                <div class="token-reveal" role="status">
                    <p>{t("Copy this token now; it won't be shown again.")}</p>
                    <code>{token.clone()}</code>
                    <button class="button" on:click=move |_| {
                        let _ = window().navigator().clipboard().write_text(&token);
                        app.toast(t("Copied"));
                    }>{t("Copy")}</button>
                </div>
            })}
        </section>
        <section class="settings-section">
            <h3>{t("Delete account")}</h3>
            <p class="muted small">{t("Deletes your account and everything in it: feeds, entries, rules, lists, chats and settings. This can't be undone.")}</p>
            <Show when=move || confirm_delete.get() fallback=move || view! {
                <button class="button danger" on:click=move |_| confirm_delete.set(true)>{t("Delete my account…")}</button>
            }>
                <div class="token-form">
                    <input type="password" placeholder=t("Your password") aria-label=t("Your password") autocomplete="current-password"
                        prop:value=move || delete_pw.get() on:input=move |ev| delete_pw.set(event_target_value(&ev)) />
                    <button class="button danger" on:click=delete_account>{t("Delete everything")}</button>
                    <button class="button" on:click=move |_| confirm_delete.set(false)>{t("Cancel")}</button>
                </div>
            </Show>
        </section>
    }
}

/// Settings › Users (admins): add users, reset passwords, disable, delete,
/// and open sign-up.
#[component]
pub fn UsersTab() -> impl IntoView {
    let app = app();
    let me = session().user;
    let users: RwSignal<Vec<User>> = RwSignal::new(vec![]);
    let server: RwSignal<Option<ServerSettings>> = RwSignal::new(None);
    let form = RwSignal::new(AdminNewUser::default());
    let reload = move || {
        spawn_local(async move {
            match api::users().await {
                Ok(u) => users.set(u),
                Err(e) => app.error(e.message),
            }
        })
    };
    reload();
    spawn_local(async move {
        if let Ok(s) = api::server_settings().await {
            server.set(Some(s));
        }
    });

    let patch = move |id: i64, p: AdminUserPatch, done: String| {
        spawn_local(async move {
            match api::update_user(id, &p).await {
                Ok(u) => {
                    if u.id == me.get_untracked().id {
                        me.set(u);
                    }
                    app.toast(done);
                    reload();
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let u = form.get_untracked();
        spawn_local(async move {
            match api::create_user(&u).await {
                Ok(u) => {
                    app.toast(tf!("Added {email}", email = u.email));
                    form.set(AdminNewUser::default());
                    reload();
                }
                Err(e) => app.error(e.message),
            }
        });
    };
    let set_signup = move |on: bool| {
        spawn_local(async move {
            match api::save_server_settings(&ServerSettings { allow_signup: on }).await {
                Ok(s) => server.set(Some(s)),
                Err(e) => app.error(e.message),
            }
        });
    };

    view! {
        <section class="settings-section">
            <h3>{t("Sign-up")}</h3>
            <label class="setting">
                <span class="setting-text"><span>{t("Anyone can create an account")}</span>
                    <small>{t("Off: only admins add users (below). Turn on only if everyone who can reach this server should be able to join.")}</small></span>
                <input type="checkbox" class="switch" role="switch"
                    prop:checked=move || server.with(|s| s.as_ref().is_some_and(|s| s.allow_signup))
                    on:change=move |ev| set_signup(event_target_checked(&ev)) />
            </label>
        </section>
        <section class="settings-section">
            <h3>{t("Users")}</h3>
            <ul class="health users" role="list">
                <For each=move || users.get() key=|u| (u.id, u.admin, u.disabled, u.name.clone()) children=move |u| {
                    let id = u.id;
                    let is_me = u.id == me.get_untracked().id;
                    let (admin, disabled) = (u.admin, u.disabled);
                    let email = u.email.clone();
                    view! {
                        <li class:disabled=disabled>
                            <div>
                                <strong>
                                    {if u.name.is_empty() { u.email.clone() } else { u.name.clone() }}
                                    {admin.then(|| view! { <span class="pill">{t("Admin")}</span> })}
                                    {disabled.then(|| view! { <span class="pill">{t("Disabled")}</span> })}
                                    {is_me.then(|| view! { <span class="pill">{t("You")}</span> })}
                                </strong>
                                <small class="muted">{tf!("{email} · last signed in {when}", email = u.email,
                                    when = u.last_login_at.map(relative_time).unwrap_or_else(|| t("never")))}</small>
                            </div>
                            <div class="row-buttons">
                                <button class="button" on:click=move |_| patch(id, AdminUserPatch { admin: Some(!admin), ..Default::default() },
                                    if admin { t("No longer an admin") } else { t("Now an admin") })>
                                    {if admin { t("Remove admin") } else { t("Make admin") }}
                                </button>
                                <button class="button" on:click=move |_| {
                                    let Ok(Some(pw)) = window().prompt_with_message(&tf!("New password for {email} (at least {n} characters). They'll be signed out everywhere.", email = email, n = PASSWORD_MIN)) else { return };
                                    if !pw.is_empty() {
                                        patch(id, AdminUserPatch { password: Some(pw), ..Default::default() }, t("Password set"));
                                    }
                                }>{t("Set password")}</button>
                                {(!is_me).then(|| view! {
                                    <button class="button" on:click=move |_| patch(id, AdminUserPatch { disabled: Some(!disabled), ..Default::default() },
                                        if disabled { t("Enabled") } else { t("Disabled and signed out") })>
                                        {if disabled { t("Enable") } else { t("Disable") }}
                                    </button>
                                    <button class="button danger" on:click=move |_| {
                                        if window().confirm_with_message(&t("Delete this user and everything in their library? This can't be undone.")).unwrap_or(false) {
                                            spawn_local(async move {
                                                match api::delete_user(id).await {
                                                    Ok(()) => { app.toast(t("User deleted")); reload(); }
                                                    Err(e) => app.error(e.message),
                                                }
                                            });
                                        }
                                    }>{t("Delete")}</button>
                                })}
                            </div>
                        </li>
                    }
                } />
            </ul>
        </section>
        <form class="settings-section" on:submit=add>
            <h3>{t("Add a user")}</h3>
            <div class="form-grid add-user">
                <label>{t("Email")}
                    <input type="email" required autocomplete="off" prop:value=move || form.with(|f| f.email.clone())
                        on:input=move |ev| form.update(|f| f.email = event_target_value(&ev)) /></label>
                <label>{t("Name")}
                    <input type="text" autocomplete="off" prop:value=move || form.with(|f| f.name.clone())
                        on:input=move |ev| form.update(|f| f.name = event_target_value(&ev)) /></label>
                <label>{t("Starting password")}
                    <input type="text" required autocomplete="off" minlength=PASSWORD_MIN.to_string() prop:value=move || form.with(|f| f.password.clone())
                        on:input=move |ev| form.update(|f| f.password = event_target_value(&ev)) /></label>
            </div>
            <label class="setting">
                <span class="setting-text"><span>{t("Admin")}</span><small>{t("Can manage users and server-wide settings.")}</small></span>
                <input type="checkbox" class="switch" role="switch" prop:checked=move || form.with(|f| f.admin)
                    on:change=move |ev| form.update(|f| f.admin = event_target_checked(&ev)) />
            </label>
            <p class="muted small">{t("Share the password with them yourself; they can change it in Settings › Account.")}</p>
            <button class="button primary" type="submit">{t("Add user")}</button>
        </form>
    }
}
