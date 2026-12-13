use crate::runtime_host::user_message_tests::test_host;

async fn insert(
    pool: &sqlx::SqlitePool,
    id: &str,
    tool: &str,
    duration: Option<i64>,
    category: Option<&str>,
    outcome: &str,
) {
    sqlx::query("INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,tool_name,category,outcome,duration_ms) VALUES(?,100,'tool_call','info','mcp',?,?,?, ?,?)")
        .bind(id).bind(tool).bind(tool).bind(category).bind(outcome).bind(duration).execute(pool).await.expect("insert telemetry event");
}

#[tokio::test]
async fn profiler_summary_uses_arithmetic_median_and_nearest_rank_p95() {
    let (host, _, _directory) = test_host().await;
    let state = host.test_app_state(_directory.path().display().to_string());
    let pool = state.repository.pool();
    // The middle pair is 10 and 20; median is their arithmetic mean.
    for (i, duration) in [1, 10, 20, 30].into_iter().enumerate() {
        insert(
            pool,
            &format!("median-{i}"),
            "median",
            Some(duration),
            None,
            "success",
        )
        .await;
    }
    for i in 1..=20 {
        insert(
            pool,
            &format!("rank-{i}"),
            "rank",
            Some(i),
            Some(if i == 20 { "timeout" } else { "other" }),
            if i == 20 { "timeout" } else { "success" },
        )
        .await;
    }
    let summary = crate::operational_telemetry::query_summary(pool, 0, 101)
        .await
        .expect("summary");
    let median = summary
        .tools
        .iter()
        .find(|t| t.tool == "median")
        .expect("median summary");
    assert_eq!(median.median_ms, Some(15.0));
    let ranked = summary
        .tools
        .iter()
        .find(|t| t.tool == "rank")
        .expect("rank summary");
    assert_eq!(ranked.p95_ms, Some(19));
    assert_eq!(ranked.error_category.as_deref(), Some("timeout"));
}

#[tokio::test]
async fn profiler_percentiles_ignore_null_durations_and_empty_range_is_zeroed() {
    let (host, _, _directory) = test_host().await;
    let state = host.test_app_state(_directory.path().display().to_string());
    let pool = state.repository.pool();
    for i in 0..19 {
        insert(pool, &format!("null-{i}"), "profile", None, None, "success").await;
    }
    insert(pool, "measured", "profile", Some(77), None, "success").await;
    let summary = crate::operational_telemetry::query_summary(pool, 0, 101)
        .await
        .expect("summary");
    let tool = &summary.tools[0];
    assert_eq!(tool.calls, 20);
    assert_eq!(tool.samples, 1);
    assert_eq!(tool.median_ms, Some(77.0));
    assert_eq!(tool.p95_ms, None);

    let empty = crate::operational_telemetry::query_summary(pool, 200, 300)
        .await
        .expect("empty summary");
    assert_eq!(empty.totals.calls, 0);
    assert_eq!(empty.totals.average_duration_ms, 0);
    assert!(empty.tools.is_empty());
    assert!(empty.daily.is_empty());
}

#[tokio::test]
async fn profiler_summary_handles_ten_thousand_recursive_cte_samples() {
    let (host, _, _directory) = test_host().await;
    let state = host.test_app_state(_directory.path().display().to_string());
    let pool = state.repository.pool();
    sqlx::query("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<10000) INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,tool_name,outcome,duration_ms) SELECT 'large-'||x,100,'tool_call','info','mcp','large','large','success',x FROM n")
        .execute(pool).await.expect("seed large sample set");
    let summary = crate::operational_telemetry::query_summary(pool, 0, 101)
        .await
        .expect("summary");
    let tool = summary
        .tools
        .iter()
        .find(|t| t.tool == "large")
        .expect("large summary");
    assert_eq!(tool.calls, 10_000);
    assert_eq!(tool.samples, 10_000);
    assert_eq!(tool.median_ms, Some(5000.5));
    assert_eq!(tool.p95_ms, Some(9500));
}
