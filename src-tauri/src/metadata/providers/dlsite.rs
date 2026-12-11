use std::collections::HashSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use regex::Regex;
use scraper::{ElementRef, Html};
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

use super::html::{ACCEPT_HTML, content, date, first, image_url, nonempty, normalize, selector};
use crate::metadata::provider::{
    Context, Draft, SearchProvider, Source, field, unique_names, values,
};
use crate::metadata::transport::{Error, Request, Result};

const BASE: &str = "https://www.dlsite.com";
const SOURCE: Source = Source::Dlsite;

pub(crate) struct Dlsite;

pub(super) fn normalize_id(input: &str) -> Option<String> {
    static PRODUCT_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)(?:RJ|RE|VJ)[0-9]{4,}(?-u:\b)").unwrap());
    PRODUCT_ID
        .find(input)
        .map(|id| id.as_str().to_ascii_uppercase())
}

fn request(url: String, locale: &str, accept: &'static str) -> Result<Request> {
    let language = match locale {
        "zh_CN" => "zh-CN,zh;q=0.9,ja;q=0.8,en;q=0.7",
        "zh_TW" => "zh-TW,zh;q=0.9,ja;q=0.8,en;q=0.7",
        "en_US" => "en-US,en;q=0.9,ja;q=0.8",
        _ => "ja,en;q=0.8",
    };
    Ok(Request::get(url)?
        .header("Accept", accept)
        .header("Accept-Language", language)
        .header("Cookie", format!("adultchecked=1; locale={locale}")))
}

fn embedded_image(text: &str) -> Option<&str> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:https?:)?//[^'"\s]+\.(?:webp|jpe?g|png)(?:\?[^'"\s]*)?"#).unwrap()
    });
    URL.find(text).map(|url| url.as_str())
}

fn list_image(root: ElementRef<'_>) -> Option<String> {
    let normalize_image = |raw| {
        let url = image_url(raw, BASE)?;
        if url.starts_with("data:") {
            return None;
        }
        let url = url.replacen("/resize/", "/modpub/", 1);
        Some(match url.strip_suffix("main_240x240.jpg") {
            Some(prefix) => format!("{prefix}main.webp"),
            None => url,
        })
    };
    root.select(&selector("*"))
        .find_map(|element| {
            ["thumb-candidates", ":thumb-candidates"]
                .iter()
                .find_map(|key| normalize_image(embedded_image(element.attr(key)?)?))
        })
        .or_else(|| {
            root.select(&selector("img")).find_map(|image| {
                image
                    .attr("data-src")
                    .filter(|value| !value.is_empty())
                    .or_else(|| image.attr("src"))
                    .and_then(normalize_image)
                    .or_else(|| normalize_image(embedded_image(image.attr(":src")?)?))
            })
        })
}

fn detail_image(root: ElementRef<'_>) -> Option<String> {
    let mut fallback = None;
    for image in root.select(&selector("img, source")) {
        let srcset = image
            .attr("srcset")
            .and_then(|srcset| srcset.split(',').next())
            .and_then(|first| first.split_whitespace().next());
        for candidate in [image.attr("data-src"), srcset, image.attr("src")]
            .into_iter()
            .flatten()
            .filter_map(|raw| image_url(raw, BASE))
        {
            if candidate.contains("_img_main") {
                return Some(candidate.into_owned());
            }
            if fallback.is_none() && candidate.contains("_img_smp") {
                fallback = Some(candidate.into_owned());
            }
        }
    }
    fallback
}

fn info_cell<'a>(root: ElementRef<'a>, labels: &[&str]) -> Option<ElementRef<'a>> {
    root.select(&selector("th"))
        .find(|th| {
            let label = content(*th);
            labels.iter().any(|target| label.contains(target))
        })?
        .next_siblings()
        .find_map(ElementRef::wrap)
}

fn info_text(root: ElementRef<'_>, labels: &[&str]) -> Option<String> {
    info_cell(root, labels).map(content).and_then(nonempty)
}

fn html_tags(root: ElementRef<'_>) -> Vec<String> {
    root.select(&selector(".main_genre a"))
        .map(content)
        .chain(
            ["ジャンル", "作品形式", "販売形式", "年齢指定"]
                .into_iter()
                .filter_map(|label| info_cell(root, &[label]))
                .flat_map(|cell| cell.select(&selector("a")).map(content).collect::<Vec<_>>()),
        )
        .collect()
}

fn html_nsfw(root: ElementRef<'_>) -> Option<bool> {
    let text = info_text(root, &["年齢指定", "対象年齢"])?;
    if ["全年齢", "一般"].iter().any(|label| text.contains(label)) {
        return Some(false);
    }
    ["18", "成人向け", "R-18"]
        .iter()
        .any(|label| text.contains(label))
        .then_some(true)
}

fn search_results(root: ElementRef<'_>, limit: u32) -> Vec<Draft> {
    let result = selector(".search_result_img_box_inner");
    let row = selector("li, tr, .n_worklist_item, .worklist_item");
    let mut seen = HashSet::new();
    root.select(&result)
        .chain(
            root.select(&selector("[data-list_item_product_id]"))
                .filter_map(|element| {
                    [&result, &row]
                        .into_iter()
                        .find_map(|css| {
                            std::iter::once(element)
                                .chain(element.ancestors().filter_map(ElementRef::wrap))
                                .find(|candidate| css.matches(candidate))
                        })
                        .or(Some(element))
                }),
        )
        .filter(|element| seen.insert(element.id()))
        .filter_map(|element| {
            let id = element
                .attr("data-list_item_product_id")
                .and_then(normalize_id)
                .or_else(|| {
                    ["a.work_thumb_inner", "a[href*='product_id']"]
                        .into_iter()
                        .find_map(|css| first(element, css))
                        .and_then(|link| normalize_id(link.attr("href")?))
                })?;
            let link = [".work_name a", "[itemprop='name']", "a[href*='product_id']"]
                .into_iter()
                .find_map(|css| first(element, css))?;
            let name = [link.attr("title"), link.attr("alt")]
                .into_iter()
                .flatten()
                .find(|value| !value.is_empty())
                .map(normalize)
                .unwrap_or_else(|| content(link));
            let mut data = Map::new();
            field(&mut data, "name", nonempty(name));
            data.get("name")?;
            field(&mut data, "image", list_image(element));
            field(
                &mut data,
                "developer",
                first(element, ".maker_name a")
                    .map(content)
                    .and_then(nonempty),
            );
            Some(Draft::new(SOURCE, id, data))
        })
        .take(limit as usize)
        .collect()
}

fn transform_detail(id: String, info: &Value, html: Option<&str>) -> Result<Draft> {
    let document = html.map(Html::parse_document);
    let root = document.as_ref().map(Html::root_element);
    let dom_text = |css| {
        root.and_then(|element| first(element, css))
            .map(content)
            .and_then(nonempty)
    };
    let api_text = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            info[*key]
                .as_str()
                .and_then(|value| nonempty(normalize(value)))
        })
    };
    let name = dom_text("#work_name")
        .or_else(|| api_text(&["work_name", "product_name", "name"]))
        .ok_or_else(Error::not_found)?;
    let tags = values(&info["genre"])
        .iter()
        .filter_map(Value::as_str)
        .map(normalize)
        .chain(root.map(html_tags).unwrap_or_default())
        .collect::<Vec<_>>();
    let age = &info["age_category"];
    let nsfw = root
        .and_then(html_nsfw)
        .or_else(|| match (age.as_str(), age.as_u64()) {
            (Some("3"), _) | (_, Some(3)) => Some(true),
            (Some("1"), _) | (_, Some(1)) => Some(false),
            _ => None,
        });
    let release = root
        .and_then(|element| info_text(element, &["販売日", "発売日", "release"]))
        .or_else(|| api_text(&["regist_date"]))
        .and_then(|value| date(&value));
    let mut data = Map::new();
    field(&mut data, "name", Some(name));
    field(
        &mut data,
        "image",
        root.and_then(detail_image).or_else(|| {
            info["work_image"]
                .as_str()
                .and_then(|url| image_url(url, BASE))
                .map(|url| url.into_owned())
        }),
    );
    field(
        &mut data,
        "summary",
        dom_text("[itemprop='description']").or_else(|| api_text(&["description"])),
    );
    field(
        &mut data,
        "tags",
        Some(unique_names(tags.iter().map(String::as_str))),
    );
    field(
        &mut data,
        "developer",
        dom_text(".maker_name a")
            .or_else(|| api_text(&["circle", "brand", "maker_name", "publisher"])),
    );
    field(&mut data, "nsfw", nsfw);
    field(&mut data, "date", release);
    Ok(Draft::new(SOURCE, id, data))
}

#[async_trait]
impl SearchProvider for Dlsite {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let query: String = query.trim().nfkc().collect();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let encoded = encode_keyword(&query);
        let language = context.language;
        let locale = ["zh-CN", "zh-TW", "en"]
            .into_iter()
            .zip(["zh_CN", "zh_TW", "en_US"])
            .find_map(|(prefix, locale)| language.starts_with(prefix).then_some(locale))
            .unwrap_or("ja");
        for locale in unique_names([locale, "zh_CN"]) {
            let url = format!("{BASE}/maniax/fsr/=/language/jp/keyword/{encoded}/?locale={locale}");
            let html = context
                .transport
                .send(request(url, locale, ACCEPT_HTML)?)
                .await?;
            let rows = search_results(Html::parse_document(&html).root_element(), limit);
            if !rows.is_empty() {
                return Ok(rows);
            }
        }
        Ok(Vec::new())
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = normalize_id(id).ok_or_else(Error::invalid_id)?;
        let url = format!("{BASE}/maniax/product/info/ajax");
        let response = context
            .json(
                request(url, "ja", "application/json")?
                    .params(&[("product_id", &id), ("locale", "ja")]),
            )
            .await;
        let (info, info_error) = match response {
            Ok(mut response) => (response[&id].take(), None),
            Err(error) if error.code == "metadata_rate_limited" => return Err(error),
            Err(error) => (Value::Null, Some(error)),
        };
        let section = if id.starts_with("VJ") {
            "pro"
        } else {
            "maniax"
        };
        let url = format!("{BASE}/{section}/work/=/product_id/{id}.html?locale=ja");
        let html = match context
            .transport
            .send(request(url, "ja", ACCEPT_HTML)?)
            .await
        {
            Ok(html) => Some(html),
            Err(error) if error.code == "metadata_rate_limited" => return Err(error),
            Err(error) if info.is_null() => return Err(info_error.unwrap_or(error)),
            Err(_) => None,
        };
        transform_detail(id, &info, html.as_deref())
    }
}

fn encode_keyword(query: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in query.bytes() {
        match byte {
            b' ' => encoded.push('+'),
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                encoded.push(char::from(byte))
            }
            byte if byte.is_ascii_alphanumeric() => encoded.push(char::from(byte)),
            byte => write!(encoded, "%{byte:02X}").expect("字符串写入不会失败"),
        }
    }
    encoded
}
