//! OPML import against fixture documents.

use lumen_core::opml::{self, OpmlNode};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn opml_nested_folders_parse() {
    let doc = opml::parse(&fixture("nested.opml")).unwrap();
    assert_eq!(doc.title.as_deref(), Some("Export from another reader"));
    assert_eq!(doc.feed_count(), 5);
    let OpmlNode::Folder { name, children } = &doc.root[0] else {
        panic!("expected folder")
    };
    assert_eq!(name, "Tech");
    let OpmlNode::Folder {
        name,
        children: rust,
    } = &children[0]
    else {
        panic!()
    };
    assert_eq!(name, "Rust");
    let OpmlNode::Folder {
        name,
        children: wasm,
    } = &rust[0]
    else {
        panic!()
    };
    assert_eq!(name, "WASM");
    assert!(
        matches!(&wasm[0], OpmlNode::Feed(f) if f.xml_url == "https://leptos.example/feed.xml")
    );
    // Lower-case `xmlurl` attribute accepted.
    assert!(matches!(&rust[1], OpmlNode::Feed(f) if f.xml_url == "https://twir.example/rss.xml"));
    assert!(
        matches!(&children[1], OpmlNode::Folder { name, children } if name == "Empty folder" && children.is_empty())
    );
    assert!(
        matches!(&doc.root[1], OpmlNode::Feed(f) if f.title.as_deref() == Some("Top level & co"))
    );
    // Children of a feed outline are hoisted next to it.
    assert!(matches!(&doc.root[3], OpmlNode::Feed(f) if f.xml_url == "https://child.example/rss"));
}

#[test]
fn opml_rejects_non_opml() {
    assert!(opml::parse("<html></html>").is_err());
    assert!(opml::parse("<opml><body><outline text='x'></body></opml>").is_err());
}

#[test]
fn opml_export_reimports_to_the_same_tree() {
    let doc = opml::parse(&fixture("nested.opml")).unwrap();
    let again = opml::parse(&opml::export(&doc)).unwrap();
    assert_eq!(again.feed_count(), doc.feed_count());
    assert_eq!(again.root.len(), doc.root.len());
    let urls = |d: &opml::OpmlDoc| {
        d.feeds()
            .iter()
            .map(|f| f.xml_url.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(urls(&again), urls(&doc));
    let OpmlNode::Folder { children, .. } = &again.root[0] else {
        panic!("expected folder")
    };
    assert!(
        matches!(&children[1], OpmlNode::Folder { name, children } if name == "Empty folder" && children.is_empty())
    );
}
