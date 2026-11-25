//! Debug helper: `cargo run -p lumen-core --example dump -- <file> <url>` prints the parsed feed.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let body = std::fs::read(&args[1]).expect("read file");
    let url = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("https://example.com/feed");
    match lumen_core::parse::parse_feed(&body, url) {
        Ok(f) => {
            println!(
                "title={:?} image={:?} lang={:?}",
                f.title, f.image, f.language
            );
            for e in &f.entries {
                println!(
                    "- {:?} author={:?} url={:?} avatar={:?} lang={:?}",
                    e.title, e.author, e.author_url, e.author_avatar, e.language
                );
                for m in &e.media {
                    println!(
                        "    media {:?} {} preview={:?} dur={:?}",
                        m.kind, m.url, m.preview_url, m.duration_secs
                    );
                }
                for a in &e.attachments {
                    println!(
                        "    attach {} {:?} dur={:?}",
                        a.url, a.mime, a.duration_secs
                    );
                }
                for l in &e.extra_links {
                    println!("    extra {} {:?}", l.url, l.kind);
                }
            }
        }
        Err(e) => println!("error: {e}"),
    }
}
