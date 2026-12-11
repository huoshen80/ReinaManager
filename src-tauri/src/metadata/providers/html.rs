use std::sync::LazyLock;

use regex::Regex;
use scraper::{ElementRef, Selector};

pub(super) const ACCEPT_HTML: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";

pub(super) fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("内置 CSS 选择器必须有效")
}

pub(super) fn first<'a>(root: ElementRef<'a>, css: &str) -> Option<ElementRef<'a>> {
    root.select(&selector(css)).next()
}

pub(super) fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn content(element: ElementRef<'_>) -> String {
    normalize(&element.text().collect::<String>())
}

pub(super) fn nonempty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

pub(super) fn date(text: &str) -> Option<String> {
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([0-9]{4})\D+([0-9]{1,2})\D+([0-9]{1,2})").unwrap());
    let text = normalize(text);
    if let Some(parts) = DATE.captures(&text) {
        return Some(format!("{}-{:0>2}-{:0>2}", &parts[1], &parts[2], &parts[3]));
    }
    nonempty(text)
}

pub(super) fn image_url<'a>(raw: &'a str, base: &str) -> Option<std::borrow::Cow<'a, str>> {
    let text = raw.trim();
    match text {
        "" => None,
        text if text.starts_with("//") => Some(format!("https:{text}").into()),
        text if text.starts_with('/') => Some(format!("{base}{text}").into()),
        text => Some(text.into()),
    }
}
