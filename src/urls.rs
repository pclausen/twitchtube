pub struct SiteConfig {
    pub start_url: &'static str,
}

pub const TWITCH: SiteConfig = SiteConfig {
    start_url: "https://www.twitch.tv",
};

pub fn start_url() -> &'static str {
    TWITCH.start_url
}

/// Turn whatever the user typed into a navigable URL.
///
/// - Empty input -> Twitch start page.
/// - Already has a scheme -> use as-is.
/// - Otherwise prepend `https://`.
pub fn normalize(input: &str) -> String {
    let input = input.trim();

    if input.is_empty() {
        return start_url().to_string();
    }

    if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{}", input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_uses_twitch() {
        assert_eq!(normalize(""), "https://www.twitch.tv");
        assert_eq!(normalize("   "), "https://www.twitch.tv");
    }

    #[test]
    fn adds_https_when_scheme_missing() {
        assert_eq!(normalize("twitch.tv"), "https://twitch.tv");
        assert_eq!(
            normalize("www.twitch.tv/directory"),
            "https://www.twitch.tv/directory"
        );
    }

    #[test]
    fn preserves_existing_scheme() {
        assert_eq!(
            normalize("https://www.twitch.tv/directory"),
            "https://www.twitch.tv/directory"
        );
        assert_eq!(
            normalize("http://localhost:3000"),
            "http://localhost:3000"
        );
    }
}
