#![cfg(windows)]

use chatcmd_runtime::{
    ApprovalDecision, BoxFuture, ExecutionPolicy, NullEventSink, OperationContext, PolicyContext,
    PolicyDecision, PolicyEngine, RuntimeConfig, RuntimeResult, ShellCreateRequest, ShellRuntime,
    ShellWriteRequest,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

struct Approve;

impl ApprovalDecision for Approve {
    fn request<'a>(&'a self, _context: &'a PolicyContext) -> BoxFuture<'a, RuntimeResult<bool>> {
        Box::pin(async { Ok(true) })
    }
}

fn runtime(root: PathBuf) -> ShellRuntime {
    ShellRuntime::new(
        RuntimeConfig {
            roots: vec![root],
            max_sessions: 2,
            ..RuntimeConfig::default()
        },
        PolicyEngine::new(
            Some(ExecutionPolicy {
                default: PolicyDecision::Allow,
                per_agent_tool: BTreeMap::new(),
                per_root: BTreeMap::new(),
            }),
            Arc::new(Approve),
        ),
        Arc::new(NullEventSink),
    )
}

#[tokio::test]
async fn windows_cmd_session_starts_in_normal_cwd_not_windows_fallback() {
    let directory = tempfile::tempdir().expect("temp directory");
    let canonical = directory
        .path()
        .canonicalize()
        .expect("canonical temp directory");
    let canonical_text = canonical.display().to_string();
    assert!(
        canonical_text.starts_with(r"\\?\"),
        "regression precondition: Windows canonicalize returns a verbatim path, got {canonical_text}"
    );
    let expected_normal = canonical_text
        .strip_prefix(r"\\?\")
        .expect("verbatim prefix")
        .to_owned();

    let runtime = runtime(directory.path().to_path_buf());
    let created = runtime
        .create(
            &OperationContext::new("windows-cmd-cwd", "agent", "shell_create"),
            ShellCreateRequest {
                request_id: "windows-cmd-cwd".to_owned(),
                working_directory: Some(directory.path().to_path_buf()),
                executable: Some(PathBuf::from("cmd.exe")),
                arguments: Vec::new(),
                environment: BTreeMap::new(),
                columns: Some(120),
                rows: Some(30),
            },
        )
        .await
        .expect("create cmd shell");
    // Canonical authorization/session identity is preserved verbatim;
    // only the path handed to the spawned process is normalized.
    assert_eq!(created.initial_working_directory, canonical);

    runtime
        .write(
            &OperationContext::new("windows-cmd-cwd-write", "agent", "shell_write"),
            ShellWriteRequest {
                request_id: "windows-cmd-cwd-write".to_owned(),
                session_id: created.session_id.clone(),
                text: "cd".to_owned(),
                append_new_line: true,
                input_kind: chatcmd_runtime::ShellInputKind::Interactive,
                sensitive: false,
            },
        )
        .await
        .expect("write cd to cmd shell");

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut output = String::new();
    while !output.contains(&expected_normal) {
        let read = runtime
            .read(&created.session_id, 0, 200)
            .await
            .expect("read cmd shell");
        output = read
            .events
            .iter()
            .map(|event| event.data.clone())
            .collect::<Vec<_>>()
            .join("");
        assert!(
            Instant::now() < deadline,
            "cmd did not report the normal cwd before the deadline; output: {output:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    runtime
        .close(
            &OperationContext::new("windows-cmd-cwd-close", "agent", "shell_close"),
            &created.session_id,
            true,
        )
        .await
        .expect("force close cmd shell");

    assert!(
        output.contains(&expected_normal),
        "cmd prompt/cd output must use the normal cwd {expected_normal:?}; output: {output:?}"
    );
    assert!(
        !output.contains(r"\\?\"),
        "cmd output must not contain a verbatim path; output: {output:?}"
    );
    assert!(
        !output.contains("UNC paths are not supported"),
        "cmd must not fall back to the Windows directory; output: {output:?}"
    );
}
