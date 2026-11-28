use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        // 策略与 Ask 行一起提交，避免进程中断后将只读旁问当成旧 Ask 恢复。
        db.execute_unprepared("ALTER TABLE conversation ADD COLUMN readonly_ask_policy TEXT")
            .await?;
        db.execute_unprepared("ALTER TABLE conversation ADD COLUMN readonly_ask_request_id TEXT")
            .await?;
        db.execute_unprepared(
            "CREATE UNIQUE INDEX idx_readonly_ask_request ON conversation(readonly_ask_request_id)",
        )
        .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared("DROP INDEX idx_readonly_ask_request")
            .await?;
        db.execute_unprepared("ALTER TABLE conversation DROP COLUMN readonly_ask_request_id")
            .await?;
        db.execute_unprepared("ALTER TABLE conversation DROP COLUMN readonly_ask_policy")
            .await?;
        Ok(())
    }
}
