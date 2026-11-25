//! RSSHub routes: the `rsshub://namespace/route` shorthand.

/// If `input` is an `rsshub://` URL, return the route path (without leading slash).
pub fn parse_shorthand(input: &str) -> Option<String> {
    let rest = input.trim().strip_prefix("rsshub://")?;
    let route = rest.trim_start_matches('/');
    (!route.is_empty()).then(|| route.to_string())
}

/// Build the fetch URL for `route` on the configured instance.
pub fn route_url(instance: &str, route: &str) -> String {
    format!(
        "{}/{}",
        instance.trim_end_matches('/'),
        route.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand() {
        assert_eq!(
            parse_shorthand("rsshub://github/issue/rust-lang/rust").as_deref(),
            Some("github/issue/rust-lang/rust")
        );
        assert_eq!(parse_shorthand("https://x"), None);
        assert_eq!(parse_shorthand("rsshub://"), None);
        assert_eq!(
            route_url("https://rsshub.app/", "/a/b"),
            "https://rsshub.app/a/b"
        );
    }
}
