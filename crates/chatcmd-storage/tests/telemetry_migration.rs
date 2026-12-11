use chatcmd_storage::{CURRENT_SCHEMA_VERSION, SqliteRepository};

#[tokio::test]
async fn schema_26_upgrade_adds_telemetry_without_touching_existing_records() {
    let directory = tempfile::TempDir::new().expect("temporary directory");
    let path = directory.path().join("telemetry-upgrade.db");
    let old = SqliteRepository::connect(&path, 1)
        .await
        .expect("connect old database");
    let mut migrator = sqlx::migrate::Migrator::new(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations"),
    )
    .await
    .expect("load migrations");
    migrator.migrations = migrator
        .migrations
        .into_owned()
        .into_iter()
        .filter(|migration| migration.version <= 26)
        .collect::<Vec<_>>()
        .into();
    migrator.run(old.pool()).await.expect("install schema 26");
    sqlx::query("INSERT INTO local_device(singleton_id,device_id,installation_id,name,platform,architecture,app_version,created_at_ms,updated_at_ms) VALUES(1,'device','installation','Test','windows','x64','test',1,1)")
        .execute(old.pool())
        .await
        .expect("seed device");
    sqlx::query("INSERT INTO mcp_agents(id,name,secret_hash,secret_last4,enabled,created_at_ms,updated_at_ms) VALUES('agent','Agent',randomblob(32),'test',1,1,1)")
        .execute(old.pool())
        .await
        .expect("seed agent");
    sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,allow_execute,status,generation,created_at_ms,updated_at_ms) VALUES('task','agent','device','Preserve me','mcp',1,'completed',1,1,1)")
        .execute(old.pool())
        .await
        .expect("seed task");
    sqlx::query("INSERT INTO settings(key,value_json,updated_at_ms) VALUES('preserve-setting','42',1)")
        .execute(old.pool())
        .await
        .expect("seed setting");
    old.pool().close().await;

    let (upgraded, report) = SqliteRepository::open(&path, 1).await.expect("upgrade");
    assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION);
    let task: (String, String) = sqlx::query_as("SELECT title,status FROM tasks WHERE id='task'")
        .fetch_one(upgraded.pool())
        .await
        .expect("task preserved");
    assert_eq!(task, ("Preserve me".to_owned(), "completed".to_owned()));
    let setting: String =
        sqlx::query_scalar("SELECT value_json FROM settings WHERE key='preserve-setting'")
            .fetch_one(upgraded.pool())
            .await
            .expect("setting preserved");
    assert_eq!(setting, "42");

    let table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='telemetry_events'",
    )
    .fetch_one(upgraded.pool())
    .await
    .expect("telemetry table");
    assert_eq!(table, 1);
    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='telemetry_events' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(upgraded.pool())
    .await
    .expect("telemetry indexes");
    assert_eq!(
        indexes,
        vec![
            "idx_telemetry_events_category_time",
            "idx_telemetry_events_kind_time",
            "idx_telemetry_events_severity_time",
            "idx_telemetry_events_task_time",
            "idx_telemetry_events_time",
            "idx_telemetry_events_tool_time",
        ]
    );

    sqlx::query("INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,outcome) VALUES('diag',1,'diagnostic','warning','runtime','test','failure')")
        .execute(upgraded.pool())
        .await
        .expect("insert telemetry");
    upgraded.pool().close().await;

    let (reopened, _) = SqliteRepository::open(&path, 1).await.expect("reopen");
    let telemetry: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events")
        .fetch_one(reopened.pool())
        .await
        .expect("telemetry preserved");
    assert_eq!(telemetry, 1);
    let applied: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE version=27")
            .fetch_one(reopened.pool())
            .await
            .expect("migration registry");
    assert_eq!(applied, 1, "migration 27 must run exactly once");
    let tasks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
        .fetch_one(reopened.pool())
        .await
        .expect("existing query still works");
    assert_eq!(tasks, 1);
}
