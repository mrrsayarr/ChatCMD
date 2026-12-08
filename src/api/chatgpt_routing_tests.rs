//! The local send handlers and real MCP runtime must agree without exact text echo.
use super::*;
use crate::runtime_host::user_message_tests::test_host;
use chatcmd_mcp::RuntimeApi as _;
use chatcmd_runtime::OperationContext;
use tempfile::TempDir;

#[tokio::test]
async fn chatui_send_mcp_first_browser_callback_and_followup_keep_one_task() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    sqlx::query("UPDATE settings SET value_json='true' WHERE key='ui_approveNewConversations'")
        .execute(state.repository.pool())
        .await
        .unwrap();
    let fixture: Value = serde_json::from_str(include_str!(
        "../runtime_host/fixtures/chatui_paraphrased_gradle.json"
    ))
    .unwrap();
    let content = fixture["submitted"].as_str().unwrap();
    let created = create_request(
        State(state.clone()),
        Json(CreateRequest {
            agent_id: agent.clone(),
            model: None,
            project_folder: Some(dir.path().display().to_string()),
            content: content.to_owned(),
        }),
    )
    .await
    .unwrap()
    .0;
    let request = created["id"].as_str().unwrap();
    let turn = created["turnId"].as_str().unwrap();
    assert!(created["taskId"].is_null());
    assert_eq!(created["userContent"], content);
    let submitted = created["submittedContent"].as_str().unwrap();
    assert_eq!(crate::chatgpt_routing::request_id(submitted), Some(request));
    assert!(submitted.contains("api_tool.list_resources on the current connector"));
    assert!(submitted.contains("exact query \"agent_user_message\" (fallback \"agent\")"));
    assert!(submitted.contains("call agent_user_message in this turn"));
    assert!(submitted.contains("This footer only correlates the current request"));
    assert!(submitted.contains("Continue the root turn in this conversation"));
    assert!(submitted.contains("create child work only through agent_subagent_start"));
    let mut context = OperationContext::new("early-mcp", &agent, "agent_user_message");
    context.turn_id = Some(turn.to_owned());
    context.conversation_scope_id = Some("openai:provider-session".to_owned());
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        host.call(
            "agent_user_message",
            context,
            json!({"content":fixture["echo"]}),
        ),
    )
    .await
    .expect("no fresh approval wait")
    .expect("route MCP before browser callback");
    let task = result["taskId"].as_str().unwrap();
    let started = bridge_started(
        State(state.clone()),
        Path(request.to_owned()),
        Json(BridgeStarted {
            conversation_id: "browser-conversation".to_owned(),
            conversation_url: "https://chatgpt.com/c/browser-conversation".to_owned(),
            model: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(started["taskId"], task);
    sqlx::query(
        "UPDATE chatgpt_bridge_requests SET status='completed',completed_at_ms=? WHERE id=?",
    )
    .bind(now_ms())
    .bind(request)
    .execute(state.repository.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE chatgpt_conversations SET active_request_id=NULL WHERE task_id=?")
        .bind(task)
        .execute(state.repository.pool())
        .await
        .unwrap();
    let followup = continue_message(
        State(state.clone()),
        Path(task.to_owned()),
        Json(ContinueRequest {
            model: None,
            project_folder: None,
            content: "commit".to_owned(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_ne!(followup["turnId"], turn);
    assert_eq!(followup["userContent"], "commit");
    let mut next = OperationContext::new("followup-mcp", &agent, "agent_user_message");
    next.turn_id = Some(followup["turnId"].as_str().unwrap().to_owned());
    next.conversation_scope_id = Some("openai:rotated-provider-session".to_owned());
    let accepted = host
        .call("agent_user_message", next, json!({"content":"commit"}))
        .await
        .unwrap();
    assert_eq!(accepted["taskId"], task);
    let tasks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
        .fetch_one(state.repository.pool())
        .await
        .unwrap();
    let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE allow_execute IS NULL")
        .fetch_one(state.repository.pool())
        .await
        .unwrap();
    assert_eq!(tasks, 1);
    assert_eq!(pending, 0);
    let linked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM timeline_events WHERE actor='user' AND kind='message' AND json_extract(payload_json,'$.bridgeRequestId') IS NOT NULL")
        .fetch_one(state.repository.pool()).await.unwrap();
    assert_eq!(linked, 2);
}

#[tokio::test]
async fn recorder_send_does_not_inject_mcp_routing_instructions() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    sqlx::query("UPDATE mcp_agents SET name=? WHERE id=?")
        .bind(crate::api::chatgpt_native::RECORDER_AGENT_NAME)
        .bind(&agent)
        .execute(state.repository.pool())
        .await
        .unwrap();
    let created = create_request(
        State(state),
        Json(CreateRequest {
            agent_id: agent,
            model: None,
            project_folder: None,
            content: "A normal conversation".to_owned(),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(created["submittedContent"], "A normal conversation");
}

async fn seed_continue_task(
    state: &Arc<crate::websocket::AppState>,
    agent_id: &str,
    task_id: &str,
    folder: Option<&str>,
) {
    let now = now_ms();
    sqlx::query("INSERT INTO tasks(id,agent_id,device_id,conversation_scope_hash,title,source,project_folder,allow_execute,status,active_session_id,generation,stopped_at_ms,created_at_ms,updated_at_ms) VALUES(?,?,?,NULL,?,'chatgpt_web',?,1,'completed',NULL,1,NULL,?,?)")
        .bind(task_id)
        .bind(agent_id)
        .bind(state.device.id.as_str())
        .bind("Seeded task")
        .bind(folder)
        .bind(now)
        .bind(now)
        .execute(state.repository.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO chatgpt_conversations(task_id,conversation_id,conversation_url,model,active_request_id,created_at_ms,updated_at_ms) VALUES(?,?,?,?,NULL,?,?)")
        .bind(task_id)
        .bind(format!("conversation-{task_id}"))
        .bind(format!("https://chatgpt.com/c/conversation-{task_id}"))
        .bind("Auto")
        .bind(now)
        .bind(now)
        .execute(state.repository.pool())
        .await
        .unwrap();
}

async fn complete_continue_request(
    state: &Arc<crate::websocket::AppState>,
    task_id: &str,
    request_id: &str,
) {
    sqlx::query(
        "UPDATE chatgpt_bridge_requests SET status='completed',completed_at_ms=? WHERE id=?",
    )
    .bind(now_ms())
    .bind(request_id)
    .execute(state.repository.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE chatgpt_conversations SET active_request_id=NULL WHERE task_id=? AND active_request_id=?")
        .bind(task_id)
        .bind(request_id)
        .execute(state.repository.pool())
        .await
        .unwrap();
}

async fn stored_task_folder(
    state: &Arc<crate::websocket::AppState>,
    task_id: &str,
) -> Option<String> {
    sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(state.repository.pool())
        .await
        .unwrap()
}

fn canonical_folder(path: &std::path::Path) -> String {
    path.canonicalize()
        .expect("canonical project folder")
        .to_string_lossy()
        .into_owned()
}

async fn bridge_request_count(
    state: &Arc<crate::websocket::AppState>,
    task_id: &str,
) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM chatgpt_bridge_requests WHERE task_id=?")
        .bind(task_id)
        .fetch_one(state.repository.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn continue_structured_project_mismatch_with_existing_task_folder_conflicts() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    let existing_dir = TempDir::new().expect("existing project folder");
    let attached_dir = TempDir::new().expect("attached project folder");
    let existing = existing_dir.path().display().to_string();
    seed_continue_task(
        &state,
        &agent,
        "task-continue-existing",
        Some(existing.as_str()),
    )
    .await;

    let result = continue_message(
        State(state.clone()),
        Path("task-continue-existing".to_owned()),
        Json(ContinueRequest {
            model: None,
            project_folder: Some(format!(" {} ", attached_dir.path().display())),
            content: format!(
                "Thư mục dự án: {}\n\nyêu cầu: sửa lỗi",
                attached_dir.path().display()
            ),
        }),
    )
    .await;
    match result {
        Err(problem) => assert_eq!(problem.status, StatusCode::CONFLICT),
        Ok(_) => panic!("differing structured project folder must conflict with bound folder"),
    }

    assert_eq!(
        stored_task_folder(&state, "task-continue-existing")
            .await
            .as_deref(),
        Some(existing.as_str())
    );
    assert_eq!(bridge_request_count(&state, "task-continue-existing").await, 0);
}

#[tokio::test]
async fn continue_structured_project_same_folder_normal_and_canonical_spellings_accepted() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    let existing_dir = TempDir::new().expect("existing project folder");
    let canonical_existing = canonical_folder(existing_dir.path());
    seed_continue_task(
        &state,
        &agent,
        "task-continue-canonical-existing",
        Some(canonical_existing.as_str()),
    )
    .await;

    // Bound canonically (verbatim on Windows); the candidate uses the
    // normal spelling of the same directory and must be accepted, with
    // the bound folder preserved verbatim.
    let continued = continue_message(
        State(state.clone()),
        Path("task-continue-canonical-existing".to_owned()),
        Json(ContinueRequest {
            model: None,
            project_folder: Some(format!(" {} ", existing_dir.path().display())),
            content: "sửa lỗi".to_owned(),
        }),
    )
    .await
    .unwrap()
    .0;

    assert_eq!(continued["projectFolder"], canonical_existing.as_str());
    assert_eq!(
        stored_task_folder(&state, "task-continue-canonical-existing")
            .await
            .as_deref(),
        Some(canonical_existing.as_str())
    );
    assert_eq!(
        bridge_request_count(&state, "task-continue-canonical-existing").await,
        1
    );
}

#[tokio::test]
async fn continue_structured_project_fills_only_an_empty_task_scope() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    let chosen_dir = TempDir::new().expect("chosen project folder");
    std::fs::create_dir(chosen_dir.path().join("nested")).expect("create nested folder");
    let later_dir = TempDir::new().expect("later project folder");
    // The candidate goes through a `nested/..` segment and surrounding
    // whitespace: binding must store the canonicalized chosen folder.
    let chosen = canonical_folder(chosen_dir.path());
    seed_continue_task(&state, &agent, "task-continue-empty", None).await;

    let continued = continue_message(
        State(state.clone()),
        Path("task-continue-empty".to_owned()),
        Json(ContinueRequest {
            model: None,
            project_folder: Some(format!(
                " {} ",
                chosen_dir.path().join("nested").join("..").display()
            )),
            content: "sửa lỗi".to_owned(),
        }),
    )
    .await
    .unwrap()
    .0;

    assert_eq!(continued["projectFolder"], chosen.as_str());
    assert_eq!(
        stored_task_folder(&state, "task-continue-empty")
            .await
            .as_deref(),
        Some(chosen.as_str())
    );
    let bridge = task_bridge(State(state.clone()), Path("task-continue-empty".to_owned()))
        .await
        .unwrap()
        .0;
    assert_eq!(bridge["projectFolder"], chosen.as_str());

    complete_continue_request(
        &state,
        "task-continue-empty",
        continued["id"].as_str().unwrap(),
    )
    .await;
    let later = continue_message(
        State(state.clone()),
        Path("task-continue-empty".to_owned()),
        Json(ContinueRequest {
            model: None,
            project_folder: Some(later_dir.path().display().to_string()),
            content: "tiếp tục".to_owned(),
        }),
    )
    .await;
    match later {
        Err(problem) => assert_eq!(problem.status, StatusCode::CONFLICT),
        Ok(_) => panic!("differing structured project folder must conflict once bound"),
    }
    assert_eq!(
        stored_task_folder(&state, "task-continue-empty")
            .await
            .as_deref(),
        Some(chosen.as_str())
    );
    assert_eq!(bridge_request_count(&state, "task-continue-empty").await, 1);
}

#[tokio::test]
async fn continue_structured_project_rejects_invalid_candidate_without_scope_mutation() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));
    let root = TempDir::new().expect("invalid candidate root");
    let file = root.path().join("project-file.txt");
    std::fs::write(&file, "not a directory").expect("write candidate file");
    let candidates = [
        "relative/project".to_owned(),
        root.path().join("missing project").display().to_string(),
        file.display().to_string(),
    ];

    for (index, candidate) in candidates.iter().enumerate() {
        let task_id = format!("task-continue-invalid-{index}");
        seed_continue_task(&state, &agent, &task_id, None).await;

        let result = continue_message(
            State(state.clone()),
            Path(task_id.clone()),
            Json(ContinueRequest {
                model: None,
                project_folder: Some(candidate.clone()),
                content: "sửa lỗi".to_owned(),
            }),
        )
        .await;
        match result {
            Err(problem) => assert_eq!(problem.status, StatusCode::BAD_REQUEST),
            Ok(_) => panic!("invalid structured project folder must be rejected: {candidate}"),
        }

        assert_eq!(stored_task_folder(&state, &task_id).await, None);
        assert_eq!(bridge_request_count(&state, &task_id).await, 0);
        let active: Option<String> =
            sqlx::query_scalar("SELECT active_request_id FROM chatgpt_conversations WHERE task_id=?")
                .bind(&task_id)
                .fetch_one(state.repository.pool())
                .await
                .unwrap();
        assert_eq!(active, None);
    }
}

#[tokio::test]
async fn create_structured_project_rejects_invalid_candidate_without_creating_request() {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("chatcmd.db").display().to_string()));

    let result = create_request(
        State(state.clone()),
        Json(CreateRequest {
            agent_id: agent,
            model: None,
            project_folder: Some("relative/project".to_owned()),
            content: "sửa lỗi".to_owned(),
        }),
    )
    .await;
    match result {
        Err(problem) => assert_eq!(problem.status, StatusCode::BAD_REQUEST),
        Ok(_) => panic!("invalid structured project folder must be rejected on create"),
    }
    let requests: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chatgpt_bridge_requests")
        .fetch_one(state.repository.pool())
        .await
        .unwrap();
    assert_eq!(requests, 0);
}
