//! Link previews looked up from this computer (SPEC.md, "Link previews"), only where the person turned it on and the
//! server gave none, or none with a picture: the page is fetched without the account's credentials or cookies, and
//! its head read by the de facto rules: Open Graph (`og:image:secure_url`, `og:image`, `og:title`,
//! `og:description`, `og:site_name`), then Twitter's cards (`twitter:image`, `twitter:title`,
//! `twitter:description`), then `<link rel="image_src">`, `<title>` and `<meta name="description">`, and last the
//! site's own icon (`apple-touch-icon`, then `icon`).

use crate::references::LinkPreview;
use crate::{Error, Result};
use std::time::Duration;
use url::Url;

/// At most this much of a page is read: the head is near its start.
const PAGE_LIMIT: usize = 1024 * 1024;
/// At most this much of a picture.
const PICTURE_LIMIT: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

/// What a page's head says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageHead {
    pub title: Option<String>,
    pub description: Option<String>,
    pub site: Option<String>,
    /// The page's picture, made absolute.
    pub image: Option<String>,
    /// The site's icon, made absolute, for a page without a picture.
    pub icon: Option<String>,
}

impl PageHead {
    /// As a preview of `link`; `None` when the head says nothing worth a card.
    pub fn preview(&self, link: &str) -> Option<LinkPreview> {
        if self.title.is_none() && self.image.is_none() {
            return None;
        }
        Some(LinkPreview {
            url: link.to_string(),
            title: self.title.clone().unwrap_or_else(|| link.to_string()),
            description: self.description.clone(),
            image_url: self.image.clone().or_else(|| self.icon.clone()),
            kind: "open-graph".into(),
            rich_object: None,
            accessible: true,
        })
    }
}

fn http() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (compatible; link preview)")
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(Error::Network)
}

/// Reads at most `limit` bytes of a response.
async fn read_limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() >= limit {
            body.truncate(limit);
            break;
        }
    }
    Ok(body)
}

fn web_address(link: &str) -> Result<Url> {
    let url = Url::parse(link).map_err(|error| Error::Address(error.to_string()))?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        _ => Err(Error::Address(format!("{link} is not a web address"))),
    }
}

/// Fetches a page (no credentials, no cookies) and reads its head.
pub async fn look_up(link: &str) -> Result<PageHead> {
    let url = web_address(link)?;
    let response = http()?.get(url).header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml").send().await?;
    let final_url = response.url().clone();
    if !response.status().is_success() {
        return Err(Error::Status { what: "a page for its preview", status: response.status().as_u16(), message: None });
    }
    let html = read_limited(response, PAGE_LIMIT).await?;
    Ok(read_head(&String::from_utf8_lossy(&html), &final_url))
}

/// Fetches a page's picture (no credentials, no cookies).
pub async fn picture(link: &str) -> Result<Vec<u8>> {
    let response = http()?.get(web_address(link)?).send().await?;
    if !response.status().is_success() {
        return Err(Error::Status { what: "a preview's picture", status: response.status().as_u16(), message: None });
    }
    read_limited(response, PICTURE_LIMIT).await
}

/// A page's head, read by the de facto rules, its addresses made absolute against `page` (or the head's `<base>`).
pub fn read_head(html: &str, page: &Url) -> PageHead {
    let head_end = html.to_ascii_lowercase().find("</head").unwrap_or(html.len());
    let head = &html[..head_end];
    let tags = tags(head);
    let mut base = page.clone();
    if let Some(href) = tags.iter().find(|(name, _)| name == "base").and_then(|(_, attributes)| attribute(attributes, "href")) {
        if let Ok(resolved) = page.join(&href) {
            base = resolved;
        }
    }
    let meta = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|key| {
            tags.iter().filter(|(name, _)| name == "meta").find_map(|(_, attributes)| {
                let named = attribute(attributes, "property").or_else(|| attribute(attributes, "name"))?;
                (named.eq_ignore_ascii_case(key)).then(|| attribute(attributes, "content")).flatten().map(|content| content.trim().to_string()).filter(|content| !content.is_empty())
            })
        })
    };
    let link = |rels: &[&str]| -> Option<String> {
        rels.iter().find_map(|wanted| {
            tags.iter().filter(|(name, _)| name == "link").find_map(|(_, attributes)| {
                let rel = attribute(attributes, "rel")?;
                rel.split_ascii_whitespace().any(|part| part.eq_ignore_ascii_case(wanted)).then(|| attribute(attributes, "href")).flatten()
            })
        })
    };
    let absolute = |address: String| base.join(address.trim()).ok().filter(|url| matches!(url.scheme(), "http" | "https")).map(String::from);
    let title_tag = head.to_ascii_lowercase().find("<title").and_then(|start| {
        let open_end = head[start..].find('>')? + start + 1;
        let close = head[open_end..].to_ascii_lowercase().find("</title")? + open_end;
        Some(decode(head[open_end..close].trim())).filter(|title| !title.is_empty())
    });
    PageHead {
        title: meta(&["og:title", "twitter:title"]).map(|title| decode(&title)).or(title_tag),
        description: meta(&["og:description", "twitter:description", "description"]).map(|text| decode(&text)),
        site: meta(&["og:site_name"]).map(|site| decode(&site)),
        image: meta(&["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"]).or_else(|| link(&["image_src"])).and_then(absolute),
        icon: link(&["apple-touch-icon", "apple-touch-icon-precomposed", "icon"]).and_then(absolute),
    }
}

/// The tags in `html` by lower-case name, with their attribute text; comments and scripts skipped.
fn tags(html: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let inner = &rest[..end];
        rest = &rest[end + 1..];
        let name_end = inner.find(|character: char| character.is_whitespace() || character == '/').unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        if name == "script" || name == "style" {
            let close = format!("</{name}");
            rest = rest.to_ascii_lowercase().find(&close).map_or("", |at| &rest[at..]);
            continue;
        }
        if !name.is_empty() && name.chars().all(|character| character.is_ascii_alphanumeric()) {
            found.push((name, inner[name_end..].to_string()));
        }
    }
    found
}

/// An attribute's value from a tag's attribute text, quoted or not, entities decoded.
fn attribute(attributes: &str, wanted: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        rest = rest.trim_start_matches(|character: char| character.is_whitespace() || character == '/');
        if rest.is_empty() {
            return None;
        }
        let name_end = rest.find(|character: char| character == '=' || character.is_whitespace()).unwrap_or(rest.len());
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let value = if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (value, remaining) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let body = &after[1..];
                    let close = body.find(quote).unwrap_or(body.len());
                    (&body[..close], body.get(close + 1..).unwrap_or(""))
                }
                _ => {
                    let close = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..close], &after[close..])
                }
            };
            rest = remaining;
            Some(value)
        } else {
            None
        };
        if name.eq_ignore_ascii_case(wanted) {
            return value.map(decode);
        }
    }
}

/// The few entities a head's text uses.
fn decode(text: &str) -> String {
    text.replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Url {
        Url::parse("https://news.example.org/articles/42?ref=x").unwrap()
    }

    #[test]
    fn open_graph_comes_first_and_addresses_are_made_absolute() {
        let html = r#"<html><head>
            <title>Fallback title</title>
            <meta name="twitter:image" content="/twitter.png">
            <meta property="og:image" content="/images/cover.jpg" />
            <meta property="og:title" content="A &amp; B">
            <meta content="What it says" property="og:description">
            <meta property="og:site_name" content="Example News">
            <link rel="apple-touch-icon" href="/touch.png">
            </head><body><meta property="og:image" content="/not-in-head.png"></body></html>"#;
        let head = read_head(html, &page());
        assert_eq!(head.title.as_deref(), Some("A & B"));
        assert_eq!(head.description.as_deref(), Some("What it says"));
        assert_eq!(head.site.as_deref(), Some("Example News"));
        assert_eq!(head.image.as_deref(), Some("https://news.example.org/images/cover.jpg"));
        assert_eq!(head.icon.as_deref(), Some("https://news.example.org/touch.png"));
    }

    #[test]
    fn twitter_cards_image_src_and_the_title_tag_stand_in() {
        let twitter = read_head(r#"<head><meta name='twitter:image:src' content='https://cdn.example.net/t.png'><title> Plain </title></head>"#, &page());
        assert_eq!(twitter.image.as_deref(), Some("https://cdn.example.net/t.png"));
        assert_eq!(twitter.title.as_deref(), Some("Plain"));
        let linked = read_head(r#"<head><base href="https://static.example.org/"><link rel="image_src" href="pic.png"><meta name=description content=Short></head>"#, &page());
        assert_eq!(linked.image.as_deref(), Some("https://static.example.org/pic.png"));
        assert_eq!(linked.description.as_deref(), Some("Short"));
    }

    #[test]
    fn a_page_with_only_an_icon_previews_with_it_and_scripts_are_skipped() {
        let html = r#"<head><script>var x = '<meta property="og:image" content="/fake.png">';</script>
            <!-- <meta property="og:title" content="commented out"> -->
            <title>Home</title><link rel="shortcut icon" href="favicon.ico"></head>"#;
        let head = read_head(html, &page());
        assert_eq!(head.image, None);
        assert_eq!(head.title.as_deref(), Some("Home"));
        let preview = head.preview("https://news.example.org/articles/42").unwrap();
        assert_eq!(preview.image_url.as_deref(), Some("https://news.example.org/articles/favicon.ico"));
        assert_eq!(PageHead::default().preview("https://x.example"), None);
    }

    #[test]
    fn only_web_addresses_are_looked_up() {
        assert!(web_address("file:///etc/passwd").is_err());
        assert!(web_address("https://example.org/").is_ok());
        let head = read_head(r#"<head><meta property="og:image" content="javascript:alert(1)"></head>"#, &page());
        assert_eq!(head.image, None);
    }
}
