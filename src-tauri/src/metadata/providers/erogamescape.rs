use std::sync::LazyLock;

use async_trait::async_trait;
use regex::Regex;
use scraper::{ElementRef, Html};
use serde_json::{Map, json};

use super::html::{ACCEPT_HTML, content, date, first, image_url, nonempty, normalize, selector};
use crate::metadata::provider::{
    Context, Draft, SearchProvider, Source, field, numeric_id, round_decimal, unique_names,
};
use crate::metadata::transport::{Error, Request, Result};

const BASE: &str = "https://erogamescape.org/~ap2/ero/toukei_kaiseki";
const SOURCE: Source = Source::Erogamescape;

pub(crate) struct ErogameScape;

fn normalize_id(input: &str) -> Option<String> {
    static GAME_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)[?&#/]game=([0-9]+)").unwrap());
    let numeric = |id: &str| -> Option<String> {
        let id = numeric_id(id).ok()?.trim_start_matches('0');
        nonempty(id.to_owned())
    };
    if let Some(capture) = GAME_ID.captures(input) {
        return numeric(&capture[1]);
    }
    if let Ok(url) = tauri_plugin_http::reqwest::Url::parse(input)
        && let Some((_, id)) = url.query_pairs().find(|(key, _)| key == "game")
    {
        return numeric(&id);
    }
    numeric(input)
}

async fn document(context: &Context<'_>, path: &str, params: &[(&str, &str)]) -> Result<String> {
    context
        .transport
        .send(
            Request::get(format!("{BASE}{path}"))?
                .params(params)
                .header("Accept", ACCEPT_HTML)
                .header("Accept-Language", "ja,en;q=0.8"),
        )
        .await
}

fn search_results(root: ElementRef<'_>, limit: u32) -> Vec<Draft> {
    let row_selector = selector("#result tr");
    let mut rows = root.select(&row_selector);
    let Some(header) = rows.next() else {
        return Vec::new();
    };
    let (mut title, mut brand, mut release) = (0, 1, 2);
    for (index, cell) in header.select(&selector("th")).enumerate() {
        match content(cell).as_str() {
            "ゲーム名" => title = index,
            "ブランド名" => brand = index,
            "発売日" => release = index,
            _ => {}
        }
    }
    rows.filter_map(|row| {
        let cells: Vec<_> = row.select(&selector("td")).collect();
        let title_cell = *cells.get(title)?;
        let anchor = first(title_cell, "a")?;
        let id = normalize_id(anchor.attr("href")?)?;
        let text = anchor
            .text()
            .chain(
                first(title_cell, "span")
                    .into_iter()
                    .flat_map(|tag| tag.text()),
            )
            .collect::<String>();
        let name = nonempty(normalize(&text))?;
        let mut data = Map::new();
        field(&mut data, "name", Some(name));
        field(
            &mut data,
            "developer",
            cells.get(brand).copied().map(content).and_then(nonempty),
        );
        field(
            &mut data,
            "date",
            cells
                .get(release)
                .copied()
                .and_then(|cell| date(&content(cell))),
        );
        Some(Draft::new(SOURCE, id, data))
    })
    .take(limit as usize)
    .collect()
}

fn score(root: ElementRef<'_>) -> Option<f64> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+(?:\.[0-9]+)?").unwrap());
    let parse = |element| {
        let text = content(element);
        let value = NUMBER.find(&text)?.as_str().parse::<f64>().ok()?;
        let value = if value > 10.0 { value / 10.0 } else { value };
        (value.is_finite() && value > 0.0).then(|| round_decimal(value, 2))
    };
    ["tr#median > td", "tr#average > td"]
        .into_iter()
        .find_map(|css| first(root, css).and_then(parse))
        .or_else(|| {
            root.select(&selector("tr")).find_map(|row| {
                let label = content(first(row, "th")?);
                (label.contains("中央値") || label.contains("平均値"))
                    .then(|| first(row, "td").and_then(parse))
                    .flatten()
            })
        })
}

fn detail(root: ElementRef<'_>, id: String) -> Result<Draft> {
    let text = |css| first(root, css).map(content).and_then(nonempty);
    let name = ["div#soft-title > span.bold", "#soft-title .bold"]
        .into_iter()
        .find_map(text)
        .ok_or_else(Error::not_found)?;
    let age = text("tr#erogame > td").unwrap_or_default();
    let age_tags = [
        "18禁",
        "非18禁",
        "抜きゲー",
        "非抜きゲー",
        "和姦もの",
        "陵辱もの",
        "どちらともいえない",
    ];
    let headers = [
        "公式ジャンル",
        "ジャンル",
        "タグ",
        "シチュエーション",
        "エロシーン",
    ];
    let tags = age_tags
        .into_iter()
        .filter(|tag| age.contains(tag))
        .map(str::to_owned)
        .chain(
            root.select(&selector("table#att_pov_table tr"))
                .filter(|row| {
                    first(*row, "th").is_some_and(|cell| headers.contains(&content(cell).as_str()))
                })
                .flat_map(|row| {
                    row.select(&selector("td a"))
                        .map(content)
                        .collect::<Vec<_>>()
                }),
        )
        .collect::<Vec<_>>();
    let mut data = Map::new();
    field(
        &mut data,
        "image",
        first(root, "div#main_image img")
            .and_then(|image| image.attr("src"))
            .and_then(|raw| image_url(raw, BASE)),
    );
    field(&mut data, "name", Some(name));
    field(&mut data, "developer", text("tr#brand > td"));
    data.insert("score".into(), json!(score(root)));
    field(
        &mut data,
        "tags",
        Some(unique_names(tags.iter().map(String::as_str))),
    );
    field(
        &mut data,
        "nsfw",
        if age.contains("非18禁") {
            Some(false)
        } else {
            age.contains("18禁").then_some(true)
        },
    );
    field(
        &mut data,
        "date",
        text("tr#sellday > td").and_then(|value| date(&value)),
    );
    Ok(Draft::new(SOURCE, id, data))
}

#[async_trait]
impl SearchProvider for ErogameScape {
    async fn search(&self, context: &Context<'_>, query: &str, limit: u32) -> Result<Vec<Draft>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let html = document(
            context,
            "/kensaku.php",
            &[
                ("category", "game"),
                ("word_category", "name"),
                ("mode", "normal"),
                ("word", query),
            ],
        )
        .await?;
        Ok(search_results(
            Html::parse_document(&html).root_element(),
            limit,
        ))
    }

    async fn get(&self, context: &Context<'_>, id: &str) -> Result<Draft> {
        let id = normalize_id(id).ok_or_else(Error::invalid_id)?;
        let html = document(context, "/game.php", &[("game", &id)]).await?;
        detail(Html::parse_document(&html).root_element(), id)
    }
}
