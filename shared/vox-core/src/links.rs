//! Links in messages, and their previews.
//!
//! Which links get a card: the first [`PREVIEWS_PER_MESSAGE`] distinct `http` and `https` links of a person's
//! message, as Talk's web app shows one. The server resolves them ([`talk_api::references`]); a link it could not
//! resolve is remembered as such, so it is not asked for again on every redraw.

use std::collections::HashMap;
use talk_api::references::LinkPreview;

pub const PREVIEWS_PER_MESSAGE: usize = 1;

/// The links in a text, in order, without repeats. Trailing punctuation that ends a sentence is left out, and a
/// closing bracket only when the link did not open one (`(see https://example.org/a_(b))`).
pub fn links_in(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for word in text.split(|character: char| character.is_whitespace() || character == '<' || character == '>') {
        // Markdown links: [text](https://...)
        let candidate = match word.find("](") {
            Some(position) => &word[position + 2..],
            None => word,
        };
        let Some(start) = candidate.find("http://").or_else(|| candidate.find("https://")) else { continue };
        let link = trim_link(&candidate[start..]);
        if link.len() > "https://".len() && !links.iter().any(|known| known == link) {
            links.push(link.to_string());
        }
    }
    links
}

fn trim_link(link: &str) -> &str {
    let mut end = link.len();
    loop {
        let trimmed = &link[..end];
        let Some(last) = trimmed.chars().last() else { break };
        let unbalanced_close = |open: char, close: char| last == close && trimmed.matches(close).count() > trimmed.matches(open).count();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '*' | '_')
            || unbalanced_close('(', ')')
            || unbalanced_close('[', ']')
            || unbalanced_close('{', '}')
        {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    &link[..end]
}

/// The links of a message that get a preview card.
pub fn preview_links(text: &str) -> Vec<String> {
    links_in(text).into_iter().take(PREVIEWS_PER_MESSAGE).collect()
}

/// What is known of a link's preview.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewState {
    /// Being resolved.
    Pending,
    Ready(LinkPreview),
    /// The server could not resolve it: show the link alone.
    None,
}

/// Whether a link's preview, as the server left it, is worth looking up from this computer: there is none, or one
/// without a picture.
pub fn wants_page(state: Option<&PreviewState>) -> bool {
    match state {
        None | Some(PreviewState::None) => true,
        Some(PreviewState::Ready(preview)) => preview.image_url.is_none(),
        Some(PreviewState::Pending) => false,
    }
}

/// The server's preview completed with what the page's own head says: its picture where the server had none, or the
/// whole card where the server had nothing.
pub fn with_page(state: Option<PreviewState>, link: &str, head: &talk_api::pages::PageHead) -> PreviewState {
    match state {
        Some(PreviewState::Ready(mut preview)) => {
            if preview.image_url.is_none() {
                preview.image_url = head.image.clone().or_else(|| head.icon.clone());
            }
            PreviewState::Ready(preview)
        }
        _ => head.preview(link).map_or(PreviewState::None, PreviewState::Ready),
    }
}

/// Previews by link, for the session's life.
#[derive(Clone, Debug, Default)]
pub struct PreviewCache {
    previews: HashMap<String, PreviewState>,
}

impl PreviewCache {
    pub fn get(&self, link: &str) -> Option<&PreviewState> {
        self.previews.get(link)
    }

    /// The links among these that have never been asked for, marked pending so they are asked for once.
    pub fn claim_unknown(&mut self, links: &[String]) -> Vec<String> {
        let mut claimed = Vec::new();
        for link in links {
            if !self.previews.contains_key(link) {
                self.previews.insert(link.clone(), PreviewState::Pending);
                claimed.push(link.clone());
            }
        }
        claimed
    }

    /// What the server answered for links that were claimed: each resolved or not.
    pub fn settle(&mut self, asked: &[String], resolved: Vec<LinkPreview>) {
        let mut by_link: HashMap<String, LinkPreview> = resolved.into_iter().map(|preview| (preview.url.clone(), preview)).collect();
        for link in asked {
            let state = by_link.remove(link).map_or(PreviewState::None, PreviewState::Ready);
            self.previews.insert(link.clone(), state);
        }
        // Previews whose link the server normalised (a trailing slash) land under the link the server gave.
        for (link, preview) in by_link {
            self.previews.insert(link, PreviewState::Ready(preview));
        }
    }

    /// A preview settled another way (looked up from this computer).
    pub fn put(&mut self, link: &str, state: PreviewState) {
        self.previews.insert(link.to_string(), state);
    }

    /// The request failed (offline): forget the claims, so they are asked for again later.
    pub fn release(&mut self, asked: &[String]) {
        for link in asked {
            if self.previews.get(link) == Some(&PreviewState::Pending) {
                self.previews.remove(link);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_links_without_trailing_punctuation() {
        assert_eq!(
            links_in("See https://example.org/a, and (https://example.org/b). Also https://example.org/a again!"),
            vec!["https://example.org/a", "https://example.org/b"]
        );
        assert_eq!(links_in("wiki https://en.wikipedia.org/wiki/Foo_(bar)."), vec!["https://en.wikipedia.org/wiki/Foo_(bar)"]);
        assert_eq!(links_in("[the docs](https://example.org/docs) <https://example.org/x>"), vec!["https://example.org/docs", "https://example.org/x"]);
        assert!(links_in("no links, just https:// and http").is_empty());
    }

    #[test]
    fn a_page_completes_what_the_server_left_out() {
        use talk_api::pages::PageHead;
        let head = PageHead { title: Some("Page".into()), image: Some("https://cdn.example/p.png".into()), ..Default::default() };
        let bare = LinkPreview { url: "https://a.example".into(), title: "From the server".into(), description: None, image_url: None, kind: "open-graph".into(), rich_object: None, accessible: true };
        let PreviewState::Ready(completed) = with_page(Some(PreviewState::Ready(bare.clone())), "https://a.example", &head) else { panic!() };
        assert_eq!((completed.title.as_str(), completed.image_url.as_deref()), ("From the server", Some("https://cdn.example/p.png")));
        let PreviewState::Ready(whole) = with_page(Some(PreviewState::None), "https://a.example", &head) else { panic!() };
        assert_eq!(whole.title, "Page");
        assert_eq!(with_page(None, "https://a.example", &PageHead::default()), PreviewState::None);
        assert!(wants_page(None) && wants_page(Some(&PreviewState::None)) && wants_page(Some(&PreviewState::Ready(bare))));
        assert!(!wants_page(Some(&PreviewState::Pending)));
    }

    #[test]
    fn only_the_first_link_gets_a_card() {
        assert_eq!(preview_links("https://a.example https://b.example"), vec!["https://a.example"]);
    }

    #[test]
    fn previews_are_asked_for_once() {
        let mut cache = PreviewCache::default();
        let links = vec!["https://a.example".to_string(), "https://b.example".to_string()];
        assert_eq!(cache.claim_unknown(&links).len(), 2);
        assert!(cache.claim_unknown(&links).is_empty());
        let preview = LinkPreview {
            url: "https://a.example".into(),
            title: "A".into(),
            description: None,
            image_url: None,
            kind: "open-graph".into(),
            rich_object: None,
            accessible: true,
        };
        cache.settle(&links, vec![preview]);
        assert!(matches!(cache.get("https://a.example"), Some(PreviewState::Ready(_))));
        assert_eq!(cache.get("https://b.example"), Some(&PreviewState::None));
        let offline = vec!["https://c.example".to_string()];
        cache.claim_unknown(&offline);
        cache.release(&offline);
        assert_eq!(cache.claim_unknown(&offline), offline);
    }
}
