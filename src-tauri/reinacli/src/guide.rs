use clap::ValueEnum;

#[derive(Clone, Copy, ValueEnum)]
pub enum Topic {
    Games,
    Metadata,
    Import,
    Collections,
    Stats,
    Runtime,
    Database,
}

impl Topic {
    fn page(self) -> &'static str {
        match self {
            Self::Games => include_str!("guide/games.md"),
            Self::Metadata => include_str!("guide/metadata.md"),
            Self::Import => include_str!("guide/import.md"),
            Self::Collections => include_str!("guide/collections.md"),
            Self::Stats => include_str!("guide/stats.md"),
            Self::Runtime => include_str!("guide/runtime.md"),
            Self::Database => include_str!("guide/database.md"),
        }
        .trim_end()
    }
}

pub fn render(topic: Option<Topic>, all: bool, json: bool) -> String {
    let mut guide = topic
        .map_or(include_str!("guide/overview.md").trim_end(), Topic::page)
        .to_owned();
    if all {
        for topic in Topic::value_variants() {
            guide.push_str("\n\n");
            guide.push_str(topic.page());
        }
    }
    if json {
        serde_json::json!({ "guide": guide }).to_string()
    } else {
        guide
    }
}
