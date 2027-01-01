use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{DbBackend, Statement};

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
                CREATE TABLE album_images (
                    id TEXT PRIMARY KEY NOT NULL,
                    game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                    extension TEXT NOT NULL CHECK(extension IN ('png', 'jpg', 'webp', 'bmp')),
                    original_name TEXT NOT NULL,
                    width INTEGER NOT NULL CHECK(width > 0),
                    height INTEGER NOT NULL CHECK(height > 0),
                    sort_order INTEGER NOT NULL CHECK(sort_order >= 0),
                    created_at INTEGER NOT NULL CHECK(created_at > 0),
                    UNIQUE(game_id, sort_order)
                );
                CREATE INDEX idx_album_images_game_order
                    ON album_images(game_id, sort_order);
                "#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_raw(Statement::from_string(
                DbBackend::Sqlite,
                "DROP TABLE album_images",
            ))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Migrator, MigratorTrait};
    use sea_orm::Database;

    #[tokio::test]
    async fn migration_is_additive_and_cascades_with_game_deletion() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        db.execute_unprepared("PRAGMA foreign_keys = ON")
            .await
            .unwrap();
        Migrator::up(&db, None).await.unwrap();
        db.execute_unprepared(
            r#"
            INSERT INTO games(id, id_type, launch_type) VALUES(1, 'custom', 'local');
            INSERT INTO album_images(
                id, game_id, extension, original_name, width, height, sort_order, created_at
            ) VALUES(
                '01900000-0000-7000-8000-000000000001',
                1, 'png', '截图.png', 1920, 1080, 0, 1765670400
            );
            "#,
        )
        .await
        .unwrap();
        db.execute_unprepared("DELETE FROM games WHERE id = 1")
            .await
            .unwrap();
        let count = db
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT COUNT(*) AS count FROM album_images",
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get::<i64>("", "count")
            .unwrap();
        assert_eq!(count, 0);
    }
}
