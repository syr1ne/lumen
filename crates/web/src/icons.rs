//! Lumen's own minimal line icons (24×24, 1.75 stroke, `currentColor`).

use leptos::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I {
    Unfold,
    Fold,
    ZoomIn,
    ZoomOut,
    Fit,
    Plus,
    Search,
    Star,
    StarFilled,
    Bookmark,
    BookmarkFilled,
    Circle,
    External,
    Refresh,
    Check,
    CheckAll,
    Folder,
    FolderOpen,
    Chevron,
    X,
    History,
    Layers,
    Inbox,
    Article,
    Social,
    Picture,
    Video,
    Audio,
    Bell,
    Link,
    Keyboard,
    Sun,
    Moon,
    Upload,
    Download,
    Back,
    Trash,
    Edit,
    Rss,
    Play,
    Pause,
    Rewind,
    Forward,
    Volume,
    VolumeOff,
    Expand,
    Collapse,
    Grid,
    Masonry,
    Gallery,
    Eye,
    Paperclip,
    Sparkle,
    Translate,
    Send,
    Stop,
    Speak,
    Bolt,
    Settings,
}

fn paths(i: I) -> &'static str {
    match i {
        // Chevrons pointing apart / together: open / close every folder.
        I::Unfold => "M7 9.5l5-5 5 5M7 14.5l5 5 5-5",
        I::Fold => "M7 4.5l5 5 5-5M7 19.5l5-5 5 5",
        I::ZoomIn => "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14zM20 20l-4-4M8 11h6M11 8v6",
        I::ZoomOut => "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14zM20 20l-4-4M8 11h6",
        I::Fit => "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5",
        I::Plus => "M12 5v14M5 12h14",
        I::Search => "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14zM20 20l-4-4",
        I::Star | I::StarFilled => {
            "M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z"
        }
        I::Bookmark | I::BookmarkFilled => "M6.5 3.5h11v17l-5.5-4-5.5 4z",
        I::Circle => "M12 7a5 5 0 1 0 0 10a5 5 0 1 0 0-10z",
        I::External => {
            "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"
        }
        I::Refresh => {
            "M20 11a8 8 0 0 0-14.3-4.9L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.9L20 16M20 20v-4h-4"
        }
        I::Check => "M5 12.5l4.5 4.5L19 7.5",
        I::CheckAll => "M2.5 12.5l4.5 4.5 9.5-9.5M11.5 16.5l.5.5 9.5-9.5",
        I::Folder => {
            "M3.5 6.5a1 1 0 0 1 1-1h5l2 2h8a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1z"
        }
        I::FolderOpen => {
            "M3.5 17.5v-11a1 1 0 0 1 1-1h5l2 2h7a1 1 0 0 1 1 1v2M3.5 17.5l2.6-6.3a1 1 0 0 1 .9-.7h13.5l-2.9 7z"
        }
        I::Chevron => "M9 6l6 6-6 6",
        I::X => "M6 6l12 12M18 6L6 18",
        I::History => "M4 12a8 8 0 1 0 2.4-5.7L4 8.5M4 4v4.5h4.5M12 8v4.5l3 2",
        I::Inbox => {
            "M3.5 13.5l2.6-7.3a1 1 0 0 1 .9-.7h10a1 1 0 0 1 .9.7l2.6 7.3v5a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1zM3.5 13.5h5l1 2h5l1-2h5"
        }
        I::Layers => "M12 3.5l8.5 4.5L12 12.5 3.5 8zM3.5 12l8.5 4.5 8.5-4.5M3.5 16l8.5 4.5 8.5-4.5",
        I::Article => "M5.5 3.5h13v17h-13zM8.5 8h7M8.5 12h7M8.5 16h4",
        I::Social => "M4 5.5h16v10H9l-5 4z",
        I::Picture => "M3.5 5.5h17v13h-17zM3.5 15l4.5-4.5 4 4 2.5-2.5 6 6M15.5 9.5a1 1 0 1 0 0 .1",
        I::Video => "M3.5 6.5h12v11h-12zM15.5 10.5l5-3v9l-5-3",
        I::Audio => {
            "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0zM19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z"
        }
        I::Bell => "M6 16.5V11a6 6 0 1 1 12 0v5.5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0",
        I::Link => {
            "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"
        }
        I::Keyboard => "M3 6.5h18v11H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10",
        I::Sun => {
            "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM12 2.5v2M12 19.5v2M4.6 4.6l1.4 1.4M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4L6 18M18 6l1.4-1.4"
        }
        I::Moon => "M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z",
        I::Upload => "M12 15V4M7.5 8.5L12 4l4.5 4.5M4.5 15v4.5h15V15",
        I::Download => "M12 4v11M7.5 10.5L12 15l4.5-4.5M4.5 15v4.5h15V15",
        I::Back => "M15 6l-6 6 6 6",
        I::Trash => "M4.5 6.5h15M9.5 6.5V4.5h5v2M6.5 6.5l1 13h9l1-13",
        I::Edit => "M4.5 19.5l1-4L16 5l3 3L8.5 18.5zM14 7l3 3",
        I::Rss => "M5 5a14 14 0 0 1 14 14M5 11a8 8 0 0 1 8 8M6 18a1 1 0 1 0 0 .1",
        I::Play => "M8 5.5v13l10.5-6.5z",
        I::Pause => "M8 5.5v13M16 5.5v13",
        // Circular arrow with "10" ticks kept abstract: arrow + bar.
        I::Rewind => "M4 12a8 8 0 1 0 2.3-5.6L4 8.5M4 4v4.5h4.5M10 9.5v5M13 9.5h2v5h-2z",
        I::Forward => "M20 12a8 8 0 1 1-2.3-5.6L20 8.5M20 4v4.5h-4.5M9 9.5v5M12 9.5h2v5h-2z",
        I::Volume => {
            "M4 9.5h3.5L12 5.5v13l-4.5-4H4zM15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"
        }
        I::VolumeOff => "M4 9.5h3.5L12 5.5v13l-4.5-4H4zM16 9.5l5 5M21 9.5l-5 5",
        I::Expand => "M14.5 4.5h5v5M9.5 19.5h-5v-5M19.5 4.5l-6 6M4.5 19.5l6-6",
        I::Collapse => "M19.5 9.5h-5v-5M4.5 14.5h5v5M14.5 9.5l6-6M9.5 14.5l-6 6",
        I::Grid => "M4.5 4.5h6v6h-6zM13.5 4.5h6v6h-6zM4.5 13.5h6v6h-6zM13.5 13.5h6v6h-6z",
        I::Masonry => "M4.5 4.5h6v9h-6zM13.5 4.5h6v5h-6zM4.5 16.5h6v3h-6zM13.5 12.5h6v7h-6z",
        I::Gallery => "M7.5 7.5h13v11h-13zM4 15.5v-11h13M7.5 15.5l3.5-3.5 3 3 2-2 4.5 4.5",
        I::Eye => {
            "M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5z"
        }
        I::Bolt => "M13 3L5 13.5h6L10 21l8-10.5h-6z",
        // An eight-tooth gear around a hub.
        I::Settings => {
            "M10.33 5.3L10.75 3.09h2.5l.42 2.21A6.9 6.9 0 0 1 15.55 6.09l1.87-1.28 1.77 1.77-1.28 1.87A6.9 6.9 0 0 1 18.7 10.33l2.21.42v2.5l-2.21.42A6.9 6.9 0 0 1 17.91 15.55l1.28 1.87-1.77 1.77-1.87-1.28A6.9 6.9 0 0 1 13.67 18.7l-.42 2.21h-2.5l-.42-2.21A6.9 6.9 0 0 1 8.45 17.91l-1.87 1.28-1.77-1.77 1.28-1.87A6.9 6.9 0 0 1 5.3 13.67l-2.21-.42v-2.5l2.21-.42A6.9 6.9 0 0 1 6.09 8.45L4.81 6.58l1.77-1.77 1.87 1.28A6.9 6.9 0 0 1 10.33 5.3zM12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6z"
        }
        // Four-pointed star.
        I::Sparkle => {
            "M12 3l1.9 5.6L19.5 10.5l-5.6 1.9L12 18l-1.9-5.6L4.5 10.5l5.6-1.9zM18.5 16.5l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7z"
        }
        // A and a glyph-like stroke: "translate".
        I::Translate => {
            "M4 5h8M8 3v2M5.5 5c.8 3 3 5.5 6 7M10.5 5c-.8 3.5-3 6.5-6.5 8M13 21l4-10 4 10M14.6 17h4.8"
        }
        I::Send => "M4 12l16-8-6 16-2.5-6.5z M11.5 13.5L20 4",
        I::Stop => "M7 7h10v10H7z",
        I::Speak => "M4 10v4h3l4 4V6L7 10zM15 9.5a3.5 3.5 0 0 1 0 5M17.5 7a7 7 0 0 1 0 10",
        I::Paperclip => {
            "M19 11.5l-7.2 7.2a4.5 4.5 0 0 1-6.4-6.4l7.6-7.6a3 3 0 0 1 4.2 4.2l-7.5 7.5a1.5 1.5 0 0 1-2.1-2.1l6.9-6.9"
        }
    }
}

fn filled(i: I) -> bool {
    matches!(i, I::StarFilled | I::BookmarkFilled | I::Play)
}

#[component]
pub fn Icon(i: I, #[prop(optional)] size: Option<u32>) -> impl IntoView {
    let s = size.unwrap_or(18);
    let fill = if filled(i) { "currentColor" } else { "none" };
    view! {
        <svg class="icon" width=s height=s viewBox="0 0 24 24" fill=fill stroke="currentColor"
            stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d=paths(i) />
        </svg>
    }
}

pub fn view_icon(v: lumen_types::ViewType) -> I {
    use lumen_types::ViewType::*;
    match v {
        Articles => I::Article,
        Social => I::Social,
        Pictures => I::Picture,
        Videos => I::Video,
        Audio => I::Audio,
        Notifications => I::Bell,
    }
}
