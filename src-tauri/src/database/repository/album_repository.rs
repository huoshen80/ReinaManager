use crate::entity::{album_image, games};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityTrait, QueryFilter,
    QueryOrder, Set, Statement,
};

pub struct AlbumRepository;

impl AlbumRepository {
    /// 相册顺序由后端持久化，避免前端因对象键顺序变化而改变大图翻页次序。
    pub async fn list<C: ConnectionTrait>(
        db: &C,
        game_id: i32,
    ) -> Result<Vec<album_image::Model>, DbErr> {
        album_image::Entity::find()
            .filter(album_image::Column::GameId.eq(game_id))
            .order_by_asc(album_image::Column::SortOrder)
            .order_by_asc(album_image::Column::CreatedAt)
            .all(db)
            .await
    }

    pub async fn list_all<C: ConnectionTrait>(db: &C) -> Result<Vec<album_image::Model>, DbErr> {
        album_image::Entity::find()
            .order_by_asc(album_image::Column::GameId)
            .order_by_asc(album_image::Column::SortOrder)
            .order_by_asc(album_image::Column::CreatedAt)
            .all(db)
            .await
    }

    pub async fn find<C: ConnectionTrait>(
        db: &C,
        id: &str,
    ) -> Result<Option<album_image::Model>, DbErr> {
        album_image::Entity::find_by_id(id.to_string())
            .one(db)
            .await
    }

    pub async fn game_exists<C: ConnectionTrait>(db: &C, game_id: i32) -> Result<bool, DbErr> {
        games::Entity::find_by_id(game_id)
            .one(db)
            .await
            .map(|row| row.is_some())
    }

    pub async fn next_sort_order<C: ConnectionTrait>(db: &C, game_id: i32) -> Result<i32, DbErr> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT COALESCE(MAX(sort_order), -1) + 1 AS next_order \
                 FROM album_images WHERE game_id = ?",
                [game_id.into()],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("无法计算相册排序".into()))?;
        let next = row.try_get::<i32>("", "next_order")?;
        if next < 0 {
            return Err(DbErr::Custom("相册排序溢出".into()));
        }
        Ok(next)
    }

    pub async fn insert_in_transaction(
        transaction: &DatabaseTransaction,
        records: Vec<album_image::ActiveModel>,
    ) -> Result<(), DbErr> {
        album_image::Entity::insert_many(records)
            .exec(transaction)
            .await?;
        Ok(())
    }

    pub async fn replace_all_in_transaction(
        transaction: &DatabaseTransaction,
        records: Vec<album_image::ActiveModel>,
    ) -> Result<(), DbErr> {
        album_image::Entity::delete_many().exec(transaction).await?;
        if !records.is_empty() {
            album_image::Entity::insert_many(records)
                .exec(transaction)
                .await?;
        }
        Ok(())
    }

    pub async fn delete_in_transaction(
        transaction: &DatabaseTransaction,
        id: &str,
    ) -> Result<u64, DbErr> {
        let result = album_image::Entity::delete_by_id(id.to_string())
            .exec(transaction)
            .await?;
        Ok(result.rows_affected)
    }

    pub fn active_model(id: String, value: AlbumInsert) -> album_image::ActiveModel {
        album_image::ActiveModel {
            id: Set(id),
            game_id: Set(value.game_id),
            extension: Set(value.extension),
            original_name: Set(value.original_name),
            width: Set(value.width),
            height: Set(value.height),
            sort_order: Set(value.sort_order),
            created_at: Set(value.created_at),
        }
    }
}

pub struct AlbumInsert {
    pub game_id: i32,
    pub extension: String,
    pub original_name: String,
    pub width: i32,
    pub height: i32,
    pub sort_order: i32,
    pub created_at: i32,
}
