use std::path::PathBuf;

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use uuid::Uuid;

use crate::acp::error::AcpError;
use crate::db::entities::conversation::{self, Model as Conversation};

/// 旧旁问正文目录，备份和历史读取共用此路径入口。
pub(crate) fn root_dir() -> PathBuf {
    std::env::var_os("CODEG_DATA_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(crate::paths::codeg_home_dir)
        .join("readonly-asks")
}

pub(crate) fn history_home(request_id: &str) -> Option<PathBuf> {
    let id = Uuid::parse_str(request_id).ok()?;
    let root = root_dir();
    root.is_absolute()
        .then(|| root.join(id.simple().to_string()))
}

pub(crate) async fn row_by_native(
    db: &DatabaseConnection,
    id: &str,
) -> Result<Option<Conversation>, sea_orm::DbErr> {
    conversation::Entity::find()
        .filter(conversation::Column::ExternalId.eq(id))
        .filter(conversation::Column::ReadonlyAskPolicy.is_not_null())
        .one(db)
        .await
}

/// 拒绝恢复旧旁问；同时按行 ID 和原生会话 ID 查找，兼容缺失 external_id 的记录。
pub(crate) async fn rejects_legacy(
    db: &DatabaseConnection,
    row_id: Option<i32>,
    native_id: Option<&str>,
) -> Result<bool, AcpError> {
    let row_match = match row_id {
        Some(id) => conversation::Entity::find_by_id(id)
            .filter(conversation::Column::ReadonlyAskPolicy.is_not_null())
            .one(db)
            .await
            .map_err(|error| AcpError::protocol(error.to_string()))?
            .is_some(),
        None => false,
    };
    if row_match {
        return Ok(true);
    }
    if let Some(id) = native_id {
        return row_by_native(db, id)
            .await
            .map(|row| row.is_some())
            .map_err(|error| AcpError::protocol(error.to_string()));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::service::conversation_service;
    use crate::db::test_helpers::{fresh_in_memory_db, seed_folder};
    use crate::models::AgentType;
    use sea_orm::{ActiveModelTrait, IntoActiveModel, Set};

    #[tokio::test]
    async fn legacy_rows_are_rejected_by_row_or_native_id_only() {
        let db = fresh_in_memory_db().await;
        let folder = seed_folder(&db, "/tmp/codeg-readonly-ask").await;
        let normal =
            conversation_service::create(&db.conn, folder, AgentType::ClaudeCode, None, None)
                .await
                .unwrap();
        let ask = conversation_service::create_ask(
            &db.conn,
            normal.id,
            folder,
            AgentType::ClaudeCode,
            None,
            None,
        )
        .await
        .unwrap();
        let native_id = Uuid::new_v4().to_string();
        let mut legacy = ask.into_active_model();
        legacy.readonly_ask_policy = Set(Some("claude-acp-readonly-v1".into()));
        legacy.readonly_ask_request_id = Set(Some(Uuid::new_v4().to_string()));
        legacy.external_id = Set(None);
        let legacy = legacy.update(&db.conn).await.unwrap();

        assert!(rejects_legacy(&db.conn, Some(legacy.id), None)
            .await
            .unwrap());
        let mut legacy = legacy.into_active_model();
        legacy.external_id = Set(Some(native_id.clone()));
        legacy.update(&db.conn).await.unwrap();
        assert!(rejects_legacy(&db.conn, None, Some(&native_id))
            .await
            .unwrap());
        assert!(!rejects_legacy(&db.conn, Some(normal.id), None)
            .await
            .unwrap());
        assert!(!rejects_legacy(&db.conn, None, Some("unmatched-session"))
            .await
            .unwrap());
    }

    #[test]
    fn legacy_history_paths_stay_addressable() {
        let request_id = Uuid::new_v4().to_string();
        assert!(history_home(&request_id).is_some());
        assert!(history_home("not-a-uuid").is_none());
        assert!(root_dir().ends_with("readonly-asks"));
    }
}
