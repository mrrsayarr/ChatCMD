use super::*;
use tempfile::TempDir;

const ENDPOINT: &str = "http://127.0.0.1:18080/mcp/secret-token-value";

fn config(
    provider: &str,
    live_model_allowed: bool,
    mock_script: Option<&Path>,
) -> RuntimeResult<LocalWorkerConfig> {
    LocalWorkerConfig::parse(
        provider,
        "provider/model",
        ENDPOINT,
        mock_script,
        250,
        live_model_allowed,
    )
}

#[test]
fn config_requires_explicit_provider_model_and_loopback_endpoint() {
    let error = LocalWorkerConfig::parse("mystery", "provider/model", ENDPOINT, None, 0, false)
        .expect_err("unknown provider");
    assert_eq!(error.code, "local_worker_provider_invalid");

    let error = LocalWorkerConfig::parse("opencode", " ", ENDPOINT, None, 0, false)
        .expect_err("missing model");
    assert_eq!(error.code, "local_worker_model_required");

    let error = LocalWorkerConfig::parse(
        "opencode",
        "provider/model",
        "http://example.com/mcp/token",
        None,
        0,
        false,
    )
    .expect_err("non-loopback endpoint");
    assert_eq!(error.code, "local_worker_endpoint_not_loopback");

    let error = LocalWorkerConfig::parse("mock", "provider/model", ENDPOINT, None, 0, false)
        .expect_err("mock without script");
    assert_eq!(error.code, "local_worker_mock_script_required");

    let directory = TempDir::new().expect("temp directory");
    let script = directory.path().join("mock.cjs");
    std::fs::write(&script, "process.exit(0)").expect("mock script");
    config("mock", false, Some(&script)).expect("valid mock config");
}

#[test]
fn commands_keep_the_endpoint_out_of_argv_and_require_live_opt_in() {
    let workspace = TempDir::new().expect("temp directory");
    let script = workspace.path().join("mock.cjs");
    std::fs::write(&script, "process.exit(0)").expect("mock script");

    let mock = config("mock", false, Some(&script)).expect("mock config");
    let spec = build_command(&request(&mock, workspace.path())).expect("mock command");
    assert!(spec.program.to_ascii_lowercase().contains("node"));
    assert!(
        spec.args
            .iter()
            .all(|arg| !arg.contains("secret-token-value"))
    );
    assert_eq!(spec.env.get(MOCK_ENDPOINT_ENV), Some(&ENDPOINT.to_owned()));
    assert_eq!(
        spec.env.get(MOCK_CHILD_TASK_ENV),
        Some(&"child-task-1".to_owned())
    );
    assert_eq!(
        spec.env.get(MOCK_SUBAGENT_ENV),
        Some(&"subagent-1".to_owned())
    );

    for provider in ["opencode", "codex"] {
        let blocked = config(provider, false, None).expect("config");
        let error =
            build_command(&request(&blocked, workspace.path())).expect_err("live model disabled");
        assert_eq!(error.code, "local_worker_live_model_disabled");
    }

    let opencode = config("opencode", true, None).expect("config");
    let spec = build_command(&request(&opencode, workspace.path())).expect("opencode command");
    assert!(spec.args.iter().any(|arg| arg == "provider/model"));
    assert!(
        spec.args
            .iter()
            .all(|arg| !arg.contains("secret-token-value"))
    );
    assert!(
        spec.env
            .get("OPENCODE_CONFIG_CONTENT")
            .is_some_and(|value| value.contains(ENDPOINT))
    );
    assert!(spec.env.contains_key("OPENCODE_CONFIG_DIR"));
    #[cfg(windows)]
    if npm_shim_directory().is_some() {
        assert!(
            spec.program.to_ascii_lowercase().ends_with(".exe"),
            "batch shims cannot receive multi-line prompts: {}",
            spec.program
        );
    }
    assert_eq!(spec.cleanup_paths.len(), 1);
    for path in &spec.cleanup_paths {
        let _ = std::fs::remove_dir_all(path);
    }

    let codex = config("codex", true, None).expect("config");
    let spec = build_command(&request(&codex, workspace.path())).expect("codex command");
    assert!(spec.args.iter().any(|arg| arg == "provider/model"));
    assert!(
        spec.args
            .iter()
            .all(|arg| !arg.contains("secret-token-value"))
    );
    assert_eq!(spec.env.get(MOCK_ENDPOINT_ENV), Some(&ENDPOINT.to_owned()));
}

fn request<'a>(config: &'a LocalWorkerConfig, workspace: &'a Path) -> LocalWorkerRequest<'a> {
    LocalWorkerRequest {
        subagent_id: "subagent-1",
        child_task_id: "child-task-1",
        child_turn_id: "turn-child-1",
        prompt: "read one file",
        workspace,
        config,
    }
}

#[cfg(windows)]
fn process_running(pid: u32) -> bool {
    let output = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&output.stdout).contains(&pid.to_string())
}

#[tokio::test]
async fn supervisor_reports_a_missing_executable() {
    let supervisor = LocalWorkerSupervisor::default();
    let spec = CommandSpec {
        program: "definitely-missing-chatcmd-worker".to_owned(),
        args: Vec::new(),
        env: BTreeMap::new(),
        cwd: std::env::temp_dir(),
        cleanup_paths: Vec::new(),
    };
    let error = supervisor
        .spawn("child-missing", &spec)
        .await
        .expect_err("missing executable");
    assert_eq!(error.code, "local_worker_launch_failed");
}

#[cfg(windows)]
#[tokio::test]
async fn supervisor_owns_the_process_and_rejects_a_duplicate() {
    let directory = TempDir::new().expect("temp directory");
    let supervisor = LocalWorkerSupervisor::default();
    let spec = CommandSpec {
        program: "node".to_owned(),
        args: vec!["-e".to_owned(), "setTimeout(() => {}, 60000)".to_owned()],
        env: BTreeMap::new(),
        cwd: directory.path().to_path_buf(),
        cleanup_paths: Vec::new(),
    };
    let pid = supervisor
        .spawn("child-task-1", &spec)
        .await
        .expect("spawn supervisor worker");
    assert!(process_running(pid));

    let duplicate = supervisor
        .spawn("child-task-1", &spec)
        .await
        .expect_err("duplicate worker");
    assert_eq!(duplicate.code, "local_worker_duplicate");
    assert!(
        process_running(pid),
        "duplicate attempt must not kill the owner"
    );

    assert!(supervisor.cancel("child-task-1"));
    for _ in 0..100 {
        if !process_running(pid) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        !process_running(pid),
        "job object must terminate the worker"
    );
}
