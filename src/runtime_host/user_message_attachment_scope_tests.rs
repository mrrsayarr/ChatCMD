use serde_json::json;
use tempfile::TempDir;

use super::super::user_message_tests::{test_host, turn_context};
use super::super::*;
async fn insert_prebound_attachment_task(
    host: &RuntimeHost,
    agent_id: &str,
    task_id: &str,
    folder: &str,
) {
    sqlx::query("INSERT INTO tasks(id,agent_id,device_id,conversation_scope_hash,title,source,project_folder,status,active_session_id,generation,stopped_at_ms,created_at_ms,updated_at_ms) VALUES(?,?,?,NULL,NULL,'mcp',?,'running',NULL,1,NULL,0,0)")
        .bind(task_id)
        .bind(agent_id)
        .bind(host.device.id.as_str())
        .bind(folder)
        .execute(host.repository.pool())
        .await
        .expect("insert attachment-bound task");
}

async fn sync_prebound_task_turn(
    host: &RuntimeHost,
    agent_id: &str,
    task_id: &str,
    request_id: &str,
    turn_id: &str,
    content: String,
) -> serde_json::Value {
    let mut context = turn_context(
        request_id,
        agent_id,
        "agent_user_message",
        turn_id,
        &format!("conversation-{task_id}"),
    );
    context.task_id = Some(task_id.to_owned());
    let accepted = host
        .call_persisted("agent_user_message", context, json!({"content": content}))
        .await
        .expect("sync prebound task turn");
    assert_eq!(accepted["taskId"], task_id);
    accepted
}

#[tokio::test]
async fn labeled_project_text_never_replaces_prebound_attachment_directory() {
    // Regression: wrapper/typed project labels in the model-echoed message
    // are spoofable free text with no server-verified structured selection,
    // so they must never re-scope an already bound project folder.
    let (host, agent_id, _directory) = test_host().await;
    let attachment = TempDir::new().expect("attachment project");
    std::fs::write(attachment.path().join("AGENTS.md"), "attachment guidance")
        .expect("write attachment rules");
    let explicit = TempDir::new().expect("explicit project");
    std::fs::write(explicit.path().join("AGENTS.md"), "explicit guidance")
        .expect("write explicit rules");
    let attachment_path = attachment.path().display().to_string();
    let task_id = "task-explicit-project-override";
    insert_prebound_attachment_task(&host, &agent_id, task_id, &attachment_path).await;

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "explicit-project-user",
        "turn-explicit-project-override",
        format!(
            "Sử dụng plugin @worker\n\nThư mục dự án: {}\n\nđể thực hiện yêu cầu sau: Thư mục dự án: {} hãy sửa lỗi",
            attachment_path,
            explicit.path().display()
        ),
    )
    .await;

    assert_eq!(accepted["projectFolder"], attachment_path);
    let expected_workspace = attachment
        .path()
        .canonicalize()
        .expect("canonical attachment project")
        .to_string_lossy()
        .into_owned();
    assert_eq!(accepted["projectContext"]["workspace"], expected_workspace);
    let attachment_bundle = chatcmd_runtime::ProjectContextService::default()
        .load(attachment.path(), &[])
        .await
        .expect("load attachment bundle");
    assert_eq!(
        accepted["projectContext"]["contextRef"],
        attachment_bundle.context_ref
    );
    let stored: String = sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored project folder");
    assert_eq!(stored, attachment_path);
}

#[tokio::test]
async fn unlabeled_and_negated_mentions_keep_attachment_directory() {
    let (host, agent_id, _directory) = test_host().await;
    let attachment = TempDir::new().expect("attachment project");
    std::fs::write(attachment.path().join("AGENTS.md"), "attachment guidance")
        .expect("write attachment rules");
    let mentioned = TempDir::new().expect("mentioned project");
    let attachment_path = attachment.path().display().to_string();
    let task_id = "task-attachment-kept";
    insert_prebound_attachment_task(&host, &agent_id, task_id, &attachment_path).await;

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "unlabeled-mention-user",
        "turn-unlabeled-mention",
        format!(
            "Sử dụng plugin @worker\n\nThư mục dự án: {}\n\nđể thực hiện yêu cầu sau: đọc thêm ở {} giúp tôi",
            attachment_path,
            mentioned.path().display()
        ),
    )
    .await;
    assert_eq!(accepted["projectFolder"], attachment_path);

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "negated-label-user",
        "turn-negated-label",
        format!(
            "Không dùng thư mục dự án: {}, hãy tiếp tục dự án hiện tại",
            mentioned.path().display()
        ),
    )
    .await;
    assert_eq!(accepted["projectFolder"], attachment_path);
}

#[tokio::test]
async fn ambiguous_explicit_project_labels_keep_attachment_directory() {
    let (host, agent_id, _directory) = test_host().await;
    let attachment = TempDir::new().expect("attachment project");
    std::fs::write(attachment.path().join("AGENTS.md"), "attachment guidance")
        .expect("write attachment rules");
    let first = TempDir::new().expect("first labeled project");
    let second = TempDir::new().expect("second labeled project");
    let attachment_path = attachment.path().display().to_string();
    let task_id = "task-ambiguous-explicit-labels";
    insert_prebound_attachment_task(&host, &agent_id, task_id, &attachment_path).await;

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "ambiguous-labels-user",
        "turn-ambiguous-labels",
        format!(
            "Thư mục dự án: {}\nThư mục dự án: {}",
            first.path().display(),
            second.path().display()
        ),
    )
    .await;

    assert_eq!(accepted["projectFolder"], attachment_path);
    let expected_workspace = attachment
        .path()
        .canonicalize()
        .expect("canonical attachment project")
        .to_string_lossy()
        .into_owned();
    assert_eq!(accepted["projectContext"]["workspace"], expected_workspace);
}

#[tokio::test]
async fn duplicate_user_message_replay_never_changes_project_scope() {
    let (host, agent_id, _directory) = test_host().await;
    let attachment = TempDir::new().expect("attachment project");
    let explicit = TempDir::new().expect("explicit project");
    let attachment_path = attachment.path().display().to_string();
    let task_id = "task-duplicate-replay-scope";
    insert_prebound_attachment_task(&host, &agent_id, task_id, &attachment_path).await;
    let content = format!("Thư mục dự án: {} hãy sửa lỗi", explicit.path().display());

    let first = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "duplicate-first-user",
        "turn-duplicate-replay-scope",
        content.clone(),
    )
    .await;
    assert_eq!(first["duplicate"], false);
    assert_eq!(first["projectFolder"], attachment_path);

    // Replaying the exact old message (same turn, same content) is a
    // duplicate and must not re-scope the task.
    let replay = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "duplicate-replay-user",
        "turn-duplicate-replay-scope",
        content,
    )
    .await;
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["projectFolder"], attachment_path);
    let stored: String = sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored project folder");
    assert_eq!(stored, attachment_path);

    // An unbound task must not gain a binding from a duplicate replay either,
    // even when the mentioned path appeared after the first recording.
    let root = TempDir::new().expect("later project root");
    let later = root.path().join("later project");
    let unbound_task_id = "task-duplicate-replay-unbound";
    insert_prebound_attachment_task(&host, &agent_id, unbound_task_id, "").await;
    let later_content = format!("Kiểm tra dự án `{}`", later.display());
    let first_later = sync_prebound_task_turn(
        &host,
        &agent_id,
        unbound_task_id,
        "later-first-user",
        "turn-duplicate-replay-unbound",
        later_content.clone(),
    )
    .await;
    assert_eq!(first_later["projectFolder"], serde_json::Value::Null);

    std::fs::create_dir_all(&later).expect("create later project");
    let replay_later = sync_prebound_task_turn(
        &host,
        &agent_id,
        unbound_task_id,
        "later-replay-user",
        "turn-duplicate-replay-unbound",
        later_content,
    )
    .await;
    assert_eq!(replay_later["duplicate"], true);
    assert_eq!(replay_later["projectFolder"], serde_json::Value::Null);
    let stored_unbound: String = sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(unbound_task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored unbound project folder");
    assert_eq!(stored_unbound, "");
}

#[tokio::test]
async fn labeled_file_never_becomes_project_folder_but_stays_path_scope() {
    let (host, agent_id, _directory) = test_host().await;
    let attachment = TempDir::new().expect("attachment project");
    let other = TempDir::new().expect("other project");
    let file = other.path().join("only-file.txt");
    std::fs::write(&file, "file grant").expect("write granted file");
    let attachment_path = attachment.path().display().to_string();
    let task_id = "task-labeled-file-scope";
    insert_prebound_attachment_task(&host, &agent_id, task_id, &attachment_path).await;

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "labeled-file-user",
        "turn-labeled-file-scope",
        format!("Thư mục dự án: {} hãy sửa", file.display()),
    )
    .await;
    assert_eq!(accepted["projectFolder"], attachment_path);
    let stored: String = sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored project folder");
    assert_eq!(stored, attachment_path);

    // The labeled file keeps its baseline file-only path grant.
    let mut context = turn_context(
        "labeled-file-scope-check",
        &agent_id,
        "fs_read_text",
        "turn-labeled-file-scope",
        &format!("conversation-{task_id}"),
    );
    context.task_id = Some(task_id.to_owned());
    let scopes = host
        .task_user_path_scopes(&context)
        .await
        .expect("read task path scopes");
    assert!(
        scopes.contains(&file.canonicalize().expect("canonical granted file")),
        "labeled file must stay a file path scope: {scopes:?}"
    );
}

#[tokio::test]
async fn quoted_nonexistent_path_with_spaces_does_not_bind_parent() {
    let (host, agent_id, _directory) = test_host().await;
    let root = TempDir::new().expect("parent project root");
    let missing = root.path().join("missing project");
    assert!(!missing.exists());
    let task_id = "task-quoted-missing-path";
    insert_prebound_attachment_task(&host, &agent_id, task_id, "").await;

    let accepted = sync_prebound_task_turn(
        &host,
        &agent_id,
        task_id,
        "quoted-missing-user",
        "turn-quoted-missing-path",
        format!("Kiểm tra dự án `{}`", missing.display()),
    )
    .await;

    assert_eq!(accepted["projectFolder"], serde_json::Value::Null);
    let stored: String = sqlx::query_scalar("SELECT project_folder FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored project folder");
    assert_eq!(stored, "");

    // The exact quoted nonexistent path cannot authorize its parent as a
    // path scope either.
    let mut context = turn_context(
        "quoted-missing-scope-check",
        &agent_id,
        "fs_read_text",
        "turn-quoted-missing-path",
        &format!("conversation-{task_id}"),
    );
    context.task_id = Some(task_id.to_owned());
    let scopes = host
        .task_user_path_scopes(&context)
        .await
        .expect("read task path scopes");
    assert!(
        !scopes.contains(&root.path().canonicalize().expect("canonical parent")),
        "quoted nonexistent path must not authorize its parent: {scopes:?}"
    );
}
