use crate::database::dto::UpdateSettingsData;
use crate::entity::prelude::*;
use crate::entity::user;
use crate::entity::user::{Model, OAuthProvider};
use crate::utils::fs::validate_configured_user_path;
use sea_orm::{sea_query::OnConflict, *};
use serde_json::Value;

/// 用户设置仓库
pub struct SettingsRepository;

pub trait DbSettingsExt {
    /// 获取设置模型，并自动处理好错误转换
    async fn get_settings(&self) -> Result<Model, String>;
}

impl DbSettingsExt for DatabaseConnection {
    async fn get_settings(&self) -> Result<Model, String> {
        SettingsRepository::get_all_settings(self)
            .await
            .map_err(|e| format!("获取设置失败: {}", e))
    }
}

impl SettingsRepository {
    /// 确保用户记录存在（ID 固定为 1）
    async fn ensure_user_exists(db: &DatabaseConnection) -> Result<(), DbErr> {
        if User::find_by_id(1)
            .select_only()
            .column(user::Column::Id)
            .into_tuple::<i32>()
            .one(db)
            .await?
            .is_some()
        {
            return Ok(());
        }
        user::Entity::insert(user::ActiveModel {
            id: Set(1),
            default_le_launch: Set(false),
            default_magpie: Set(false),
            ..Default::default()
        })
        .on_conflict(OnConflict::column(user::Column::Id).do_nothing().to_owned())
        .exec_without_returning(db)
        .await?;

        Ok(())
    }

    /// 获取所有设置
    pub async fn get_all_settings(db: &DatabaseConnection) -> Result<user::Model, DbErr> {
        Self::ensure_user_exists(db).await?;

        User::find_by_id(1)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("User record not found".to_string()))
    }

    /// 批量更新设置
    pub async fn update_settings(
        db: &DatabaseConnection,
        data: UpdateSettingsData,
    ) -> Result<(), DbErr> {
        if data.save_root_path.is_some() {
            return Err(DbErr::Custom(
                "存档备份根目录必须通过 change_savedata_backup_root 更新".to_string(),
            ));
        }
        let data = data.cleaned(); // 清洗空字符串

        for path in [
            data.save_root_path.as_ref().and_then(Option::as_deref),
            data.db_backup_path.as_ref().and_then(Option::as_deref),
            data.install_root_path.as_ref().and_then(Option::as_deref),
            data.le_path.as_ref().and_then(Option::as_deref),
            data.magpie_path.as_ref().and_then(Option::as_deref),
        ]
        .into_iter()
        .flatten()
        {
            validate_configured_user_path(path).map_err(DbErr::Custom)?;
        }

        Self::ensure_user_exists(db).await?;

        let user = User::find_by_id(1)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("User record not found".to_string()))?;

        let has_le_path = data
            .le_path
            .as_ref()
            .map(Option::as_deref)
            .unwrap_or(user.le_path.as_deref())
            .is_some();
        let has_magpie_path = data
            .magpie_path
            .as_ref()
            .map(Option::as_deref)
            .unwrap_or(user.magpie_path.as_deref())
            .is_some();
        if data.default_le_launch == Some(true) && !has_le_path {
            return Err(DbErr::Custom("请先设置 LE 转区软件路径".to_string()));
        }
        if data.default_magpie == Some(true) && !has_magpie_path {
            return Err(DbErr::Custom("请先设置 Magpie 软件路径".to_string()));
        }
        let mut active: user::ActiveModel = user.into();
        if !has_le_path {
            active.default_le_launch = Set(false);
        } else if let Some(enabled) = data.default_le_launch {
            active.default_le_launch = Set(enabled);
        }
        if !has_magpie_path {
            active.default_magpie = Set(false);
        } else if let Some(enabled) = data.default_magpie {
            active.default_magpie = Set(enabled);
        }

        if let Some(token) = data.vndb_token {
            active.vndb_token = Set(token);
        }

        if let Some(path) = data.save_root_path {
            active.save_root_path = Set(path);
        }

        if let Some(path) = data.db_backup_path {
            active.db_backup_path = Set(path);
        }

        if let Some(path) = data.install_root_path {
            active.install_root_path = Set(path);
        }

        if let Some(path) = data.le_path {
            active.le_path = Set(path);
        }

        if let Some(path) = data.magpie_path {
            active.magpie_path = Set(path);
        }

        active.update(db).await?;
        Ok(())
    }

    /// 在存档目录迁移完成后更新存档备份根目录。
    pub async fn update_save_root_path(
        db: &DatabaseConnection,
        path: Option<String>,
    ) -> Result<(), DbErr> {
        let path = path.and_then(|path| {
            let path = path.trim().to_string();
            (!path.is_empty()).then_some(path)
        });

        Self::ensure_user_exists(db).await?;
        let user = User::find_by_id(1)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("User record not found".to_string()))?;
        let mut active: user::ActiveModel = user.into();
        active.save_root_path = Set(path);
        active.update(db).await?;
        Ok(())
    }

    /// 清理指定的失效存档备份记录并更新存档备份根目录。
    pub async fn update_save_root_path_and_delete_savedata_records(
        db: &DatabaseConnection,
        path: Option<String>,
        record_ids: &[i32],
    ) -> Result<(), DbErr> {
        let path = path.and_then(|path| {
            let path = path.trim().to_string();
            (!path.is_empty()).then_some(path)
        });

        Self::ensure_user_exists(db).await?;
        let transaction = db.begin().await?;
        let user = User::find_by_id(1)
            .one(&transaction)
            .await?
            .ok_or(DbErr::RecordNotFound("User record not found".to_string()))?;
        let mut active: user::ActiveModel = user.into();
        active.save_root_path = Set(path);
        active.update(&transaction).await?;
        for record_id in record_ids {
            Savedata::delete_by_id(*record_id)
                .exec(&transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    fn oauth_column(source: OAuthProvider) -> user::Column {
        match source {
            OAuthProvider::Bgm => user::Column::BgmAuth,
            OAuthProvider::Hikarinagi => user::Column::HikarinagiAuth,
            OAuthProvider::Nextmoe => user::Column::NextmoeAuth,
        }
    }

    fn parse_oauth_credentials(text: Option<String>) -> Result<Option<Value>, DbErr> {
        text.map(|text| {
            serde_json::from_str(&text).map_err(|_| DbErr::Json("OAuth 凭据不是有效 JSON".into()))
        })
        .transpose()
    }

    pub async fn get_oauth_credentials(
        db: &DatabaseConnection,
        source: OAuthProvider,
    ) -> Result<Option<Value>, DbErr> {
        let text = user::Entity::find_by_id(1)
            .select_only()
            .column(Self::oauth_column(source))
            .into_tuple::<Option<String>>()
            .one(db)
            .await?
            .flatten();
        Self::parse_oauth_credentials(text)
    }

    pub async fn save_oauth_credentials(
        db: &DatabaseConnection,
        source: OAuthProvider,
        auth: Option<&Value>,
    ) -> Result<(), DbErr> {
        Self::ensure_user_exists(db).await?;
        user::Entity::update_many()
            .col_expr(
                Self::oauth_column(source),
                sea_query::Expr::value(auth.map(Value::to_string)),
            )
            .filter(user::Column::Id.eq(1))
            .exec(db)
            .await?;
        Ok(())
    }

    pub async fn update_oauth_credentials(
        db: &DatabaseConnection,
        source: OAuthProvider,
        expected_refresh: &str,
        patch: &Value,
    ) -> Result<bool, DbErr> {
        let column = Self::oauth_column(source).to_string();
        // 条件判断与局部合并必须在同一条语句完成，保留刷新期间写回的资料。
        let saved = db.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite,
            format!("UPDATE user SET {column} = json_patch({column}, ?) WHERE id = 1 AND json_extract({column}, '$.refresh_token') = ?"),
            [patch.to_string().into(), expected_refresh.into()])).await?;
        Ok(saved.rows_affected() != 0)
    }

    pub async fn update_oauth_profile(
        db: &DatabaseConnection,
        source: OAuthProvider,
        expected_access: &str,
        patch: &Value,
    ) -> Result<Option<Value>, DbErr> {
        let column = Self::oauth_column(source).to_string();
        // 返回实际合并结果，避免查询期间又发生凭据轮换而返回另一版本。
        let row = db.query_one_raw(Statement::from_sql_and_values(DbBackend::Sqlite,
            format!("UPDATE user SET {column} = json_patch({column}, ?) WHERE id = 1 AND json_extract({column}, '$.access_token') = ? RETURNING {column} AS auth"),
            [patch.to_string().into(), expected_access.into()])).await?;
        Self::parse_oauth_credentials(
            row.map(|row| row.try_get("", "auth"))
                .transpose()?
                .flatten(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::Database;

    #[tokio::test]
    async fn clearing_tool_path_disables_default_and_blocks_reenable() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        db.execute_unprepared(
            "CREATE TABLE user (
                id INTEGER PRIMARY KEY,
                bgm_auth TEXT,
                hikarinagi_auth TEXT,
                nextmoe_auth TEXT,
                vndb_token TEXT,
                save_root_path TEXT,
                db_backup_path TEXT,
                install_root_path TEXT,
                le_path TEXT,
                magpie_path TEXT,
                default_le_launch BOOLEAN NOT NULL DEFAULT 0,
                default_magpie BOOLEAN NOT NULL DEFAULT 0
            );
            INSERT INTO user(id, le_path, default_le_launch)
            VALUES (1, 'C:/LEProc.exe', 1);",
        )
        .await
        .unwrap();

        SettingsRepository::update_settings(
            &db,
            UpdateSettingsData {
                le_path: Some(None),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let settings = SettingsRepository::get_all_settings(&db).await.unwrap();
        assert_eq!(settings.le_path, None);
        assert!(!settings.default_le_launch);

        let error = SettingsRepository::update_settings(
            &db,
            UpdateSettingsData {
                default_le_launch: Some(true),
                ..Default::default()
            },
        )
        .await;
        assert!(error.is_err());
    }
}
