use super::*;

#[tokio::test]
async fn deferred_reservation_snapshot_cannot_upgrade_after_concurrent_writer() {
    let (host, _context, _directory) = parent_fixture().await;
    let pool = host.repository.pool();
    sqlx::query(
        "INSERT INTO settings(key,value_json,updated_at_ms) VALUES('reservation-race','0',0)",
    )
    .execute(pool)
    .await
    .expect("insert race fixture");

    let mut stale = pool.begin().await.expect("begin deferred transaction");
    let _: String =
        sqlx::query_scalar("SELECT value_json FROM settings WHERE key='reservation-race'")
            .fetch_one(&mut *stale)
            .await
            .expect("take duplicate-check snapshot");
    sqlx::query("UPDATE settings SET value_json='1' WHERE key='reservation-race'")
        .execute(pool)
        .await
        .expect("commit concurrent WAL writer");
    let upgrade = sqlx::query("UPDATE settings SET value_json='2' WHERE key='reservation-race'")
        .execute(&mut *stale)
        .await;
    let error = upgrade.expect_err("a stale WAL read snapshot cannot upgrade");
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("517")
    );
    stale.rollback().await.expect("rollback stale transaction");

    let mut reservation = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .expect("acquire reservation writer lock before duplicate lookup");
    let _: String =
        sqlx::query_scalar("SELECT value_json FROM settings WHERE key='reservation-race'")
            .fetch_one(&mut *reservation)
            .await
            .expect("read inside immediate reservation transaction");
    sqlx::query("UPDATE settings SET value_json='2' WHERE key='reservation-race'")
        .execute(&mut *reservation)
        .await
        .expect("write remains valid after lookup");
    reservation.commit().await.expect("commit reservation");
}

#[tokio::test]
async fn failed_reservation_rolls_back_then_parallel_retry_is_idempotent() {
    let (host, context, _directory) = parent_fixture().await;
    let pool = host.repository.pool();
    sqlx::query("CREATE TRIGGER fail_run BEFORE INSERT ON subagent_runs BEGIN SELECT RAISE(ABORT,'fixture'); END")
        .execute(pool).await.unwrap();
    let _writer = host.start_operational_telemetry().unwrap();
    let reserve = || host.register_subagent(&context, "reader", "inspect fixture", None);
    assert_eq!(reserve().await.unwrap_err().code, "storage_error");
    host.telemetry_store.flush().await;
    let code:String=sqlx::query_scalar("SELECT error_code FROM telemetry_events WHERE operation='subagent_reservation' AND task_id=?")
        .bind(PARENT_TASK_ID).fetch_one(pool).await.unwrap();
    assert_eq!(code, "reservation_failed");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    sqlx::query("DROP TRIGGER fail_run")
        .execute(pool)
        .await
        .unwrap();
    let (a, b, c) = tokio::join!(
        reserve(),
        reserve(),
        host.register_subagent(&context, "other", "read file", None)
    );
    let first = a.unwrap();
    assert_eq!(first["childTaskId"], b.unwrap()["childTaskId"]);
    assert_ne!(first["childTaskId"], c.unwrap()["childTaskId"]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM subagent_runs")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}
