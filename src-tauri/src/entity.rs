//! 数据实体模块
//!
//! 包含所有 SeaORM 实体定义和 JSON 数据结构。

pub mod prelude;

pub mod custom_data;
pub mod identity;

// === SeaORM 实体（对应数据库表）===
pub mod collections;
pub mod game_collection_link;
pub mod game_sessions;
pub mod game_sources;
pub mod game_statistics;
pub mod games;
pub mod tasks;
pub mod user;
