//! 游戏数据实体
//!
//! games 表是核心表，包含游戏的基础信息和嵌入的 JSON 元数据列。

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

use super::custom_data::CustomData;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "games")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: TextUuid,

    #[sea_orm(column_type = "Text")]
    pub id_type: String,

    // === 核心状态 ===
    #[sea_orm(column_type = "Text", nullable)]
    pub date: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub localpath: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub executable: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub launch_type: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub steam_launch_id: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub savepath: Option<String>,
    pub autosave: Option<i32>,
    pub maxbackups: Option<i32>,
    pub clear: Option<i32>,
    pub le_launch: Option<i32>,
    pub magpie: Option<i32>,

    // === 用户覆盖元数据 ===
    #[sea_orm(column_type = "Text", nullable)]
    pub custom_data: Option<CustomData>,
    pub user_rating: Option<f64>,

    // === 时间戳 ===
    pub created_at: Option<i32>,
    pub updated_at: Option<i32>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::game_collection_link::Entity")]
    CollectionLink,
    #[sea_orm(has_many = "super::game_sources::Entity")]
    Sources,
    #[sea_orm(has_many = "super::game_sessions::Entity")]
    Sessions,
    #[sea_orm(has_one = "super::game_statistics::Entity")]
    Statistics,
}

impl Related<super::game_collection_link::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::CollectionLink.def()
    }
}

impl Related<super::game_sources::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Sources.def()
    }
}

impl Related<super::game_sessions::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Sessions.def()
    }
}

impl Related<super::game_statistics::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Statistics.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
