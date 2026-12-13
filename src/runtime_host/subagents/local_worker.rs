//! Explicit opt-in local CLI workers for ChatCMD sub-agents.
//!
//! This is a foundation, not an AI provider. The mock provider exists only for
//! development tests; OpenCode/Codex adapters build commands but require an
//! explicit live-model opt-in that is not enabled in this phase.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use chatcmd_runtime::{OperationContext, RuntimeError, RuntimeResult};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::operational_telemetry::DiagnosticEvent;

use super::RuntimeHost;

const ENV_ENABLED: &str = "CHATCMD_LOCAL_WORKER_ENABLED";
const ENV_PROVIDER: &str = "CHATCMD_LOCAL_WORKER_PROVIDER";
const ENV_MODEL: &str = "CHATCMD_LOCAL_WORKER_MODEL";
const ENV_MCP_ENDPOINT: &str = "CHATCMD_LOCAL_WORKER_MCP_ENDPOINT";
const ENV_MOCK_SCRIPT: &str = "CHATCMD_LOCAL_WORKER_MOCK_SCRIPT";
const ENV_LIVE_MODEL: &str = "CHATCMD_LOCAL_WORKER_LIVE_MODEL";
const ENV_DELAY_MS: &str = "CHATCMD_LOCAL_WORKER_DELAY_MS";

const MOCK_ENDPOINT_ENV: &str = "CHATCMD_LOCAL_MCP_ENDPOINT";
const MOCK_CHILD_TASK_ENV: &str = "CHATCMD_LOCAL_CHILD_TASK_ID";
const MOCK_CHILD_TURN_ENV: &str = "CHATCMD_LOCAL_CHILD_TURN_ID";
const MOCK_SUBAGENT_ENV: &str = "CHATCMD_LOCAL_SUBAGENT_ID";
const MOCK_WORKSPACE_ENV: &str = "CHATCMD_LOCAL_WORKSPACE";
const MOCK_MODEL_ENV: &str = "CHATCMD_LOCAL_MODEL";
const MOCK_DELAY_ENV: &str = "CHATCMD_LOCAL_WORKER_DELAY_MS";

const MARKER_PREFIX: &str = "CMDGPT_SUBAGENT_ID=";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderKind {
    OpenCode,
    Codex,
    Mock,
}

impl ProviderKind {
    fn id(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Codex => "codex",
            Self::Mock => "mock",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LocalWorkerConfig {
    provider: ProviderKind,
    model: String,
    mcp_endpoint: String,
    mock_script: Option<PathBuf>,
    delay_ms: u64,
    live_model_allowed: bool,
}

impl LocalWorkerConfig {
    pub(crate) fn requested_from_env() -> bool {
        std::env::var(ENV_ENABLED)
            .ok()
            .is_some_and(|value| truthy(&value))
    }

    pub(crate) fn from_env() -> RuntimeResult<Option<Self>> {
        if !Self::requested_from_env() {
            return Ok(None);
        }
        let provider = required_env(ENV_PROVIDER)?;
        let model = required_env(ENV_MODEL)?;
        let endpoint = required_env(ENV_MCP_ENDPOINT)?;
        let mock_script = std::env::var_os(ENV_MOCK_SCRIPT).map(PathBuf::from);
        let delay_ms = std::env::var(ENV_DELAY_MS)
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(1_500)
            .clamp(0, 60_000);
        let live_model_allowed = std::env::var(ENV_LIVE_MODEL)
            .ok()
            .is_some_and(|value| truthy(&value));
        Self::parse(
            &provider,
            &model,
            &endpoint,
            mock_script.as_deref(),
            delay_ms,
            live_model_allowed,
        )
        .map(Some)
    }

    fn parse(
        provider: &str,
        model: &str,
        endpoint: &str,
        mock_script: Option<&Path>,
        delay_ms: u64,
        live_model_allowed: bool,
    ) -> RuntimeResult<Self> {
        let provider = match provider.trim().to_ascii_lowercase().as_str() {
            "opencode" => ProviderKind::OpenCode,
            "codex" => ProviderKind::Codex,
            "mock" if cfg!(debug_assertions) => ProviderKind::Mock,
            "mock" => {
                return Err(RuntimeError::new(
                    "local_worker_provider_unsupported",
                    "the mock local worker provider is available only in debug builds",
                ));
            }
            _ => {
                return Err(RuntimeError::new(
                    "local_worker_provider_invalid",
                    "local worker provider must be explicitly configured as opencode or codex",
                ));
            }
        };
        let model = model.trim();
        if model.is_empty() {
            return Err(RuntimeError::new(
                "local_worker_model_required",
                "an explicit local worker model is required",
            ));
        }
        validate_loopback_endpoint(endpoint)?;
        let mock_script = if provider == ProviderKind::Mock {
            let script = mock_script.ok_or_else(|| {
                RuntimeError::new(
                    "local_worker_mock_script_required",
                    "the mock provider requires CHATCMD_LOCAL_WORKER_MOCK_SCRIPT",
                )
            })?;
            if !script.is_file() {
                return Err(RuntimeError::new(
                    "local_worker_mock_script_missing",
                    "the configured mock worker script does not exist",
                ));
            }
            Some(script.to_path_buf())
        } else {
            None
        };
        Ok(Self {
            provider,
            model: model.to_owned(),
            mcp_endpoint: endpoint.to_owned(),
            mock_script,
            delay_ms,
            live_model_allowed,
        })
    }
}

fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn required_env(name: &str) -> RuntimeResult<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            RuntimeError::new(
                "local_worker_config_incomplete",
                format!("{name} is required when local workers are enabled"),
            )
        })
}

fn validate_loopback_endpoint(endpoint: &str) -> RuntimeResult<()> {
    let url = reqwest::Url::parse(endpoint).map_err(|_| {
        RuntimeError::new(
            "local_worker_endpoint_invalid",
            "the local worker MCP endpoint is not a valid URL",
        )
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(RuntimeError::new(
            "local_worker_endpoint_invalid",
            "the local worker MCP endpoint must use http or https",
        ));
    }
    let host = url.host_str().unwrap_or_default();
    if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err(RuntimeError::new(
            "local_worker_endpoint_not_loopback",
            "the local worker MCP endpoint must be loopback-only",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CommandSpec {
    program: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: PathBuf,
    cleanup_paths: Vec<PathBuf>,
}

struct LocalWorkerRequest<'a> {
    subagent_id: &'a str,
    child_task_id: &'a str,
    child_turn_id: &'a str,
    prompt: &'a str,
    workspace: &'a Path,
    config: &'a LocalWorkerConfig,
}

fn build_command(request: &LocalWorkerRequest<'_>) -> RuntimeResult<CommandSpec> {
    let marker = format!("{MARKER_PREFIX}{}", request.subagent_id);
    let prompt = format!("{}\n\n{marker}", request.prompt.trim());
    match request.config.provider {
        ProviderKind::Mock => {
            let script = request.config.mock_script.as_ref().ok_or_else(|| {
                RuntimeError::new("local_worker_mock_script_required", "mock script missing")
            })?;
            let mut env = BTreeMap::new();
            env.insert(
                MOCK_ENDPOINT_ENV.to_owned(),
                request.config.mcp_endpoint.clone(),
            );
            env.insert(
                MOCK_CHILD_TASK_ENV.to_owned(),
                request.child_task_id.to_owned(),
            );
            env.insert(
                MOCK_CHILD_TURN_ENV.to_owned(),
                request.child_turn_id.to_owned(),
            );
            env.insert(MOCK_SUBAGENT_ENV.to_owned(), request.subagent_id.to_owned());
            env.insert(
                MOCK_WORKSPACE_ENV.to_owned(),
                request.workspace.display().to_string(),
            );
            env.insert(MOCK_MODEL_ENV.to_owned(), request.config.model.clone());
            env.insert(
                MOCK_DELAY_ENV.to_owned(),
                request.config.delay_ms.to_string(),
            );
            Ok(CommandSpec {
                program: chatcmd_runtime::resolve_executable("node")
                    .display()
                    .to_string(),
                args: vec![script.display().to_string()],
                env,
                cwd: request.workspace.to_path_buf(),
                cleanup_paths: Vec::new(),
            })
        }
        ProviderKind::OpenCode => {
            require_live_opt_in(request.config)?;
            // Isolate MCP configuration from the user's global config so the
            // worker cannot accidentally drive the active production endpoint.
            let config_dir = std::env::temp_dir()
                .join(format!("chatcmd-local-opencode-{}", request.subagent_id));
            std::fs::create_dir_all(&config_dir).map_err(|error| {
                RuntimeError::new(
                    "local_worker_config_failed",
                    format!("isolated OpenCode config directory could not be created: {error}"),
                )
            })?;
            let config_content = json!({
                "$schema": "https://opencode.ai/config.json",
                "mcp": {
                    "servers": {
                        "chatcmd": {
                            "type": "remote",
                            "url": request.config.mcp_endpoint,
                            "enabled": true,
                            "oauth": false
                        }
                    }
                }
            })
            .to_string();
            Ok(CommandSpec {
                program: opencode_program(),
                args: vec![
                    "run".to_owned(),
                    "--standalone".to_owned(),
                    "--archived".to_owned(),
                    "--format".to_owned(),
                    "json".to_owned(),
                    "--model".to_owned(),
                    request.config.model.clone(),
                    prompt,
                ],
                env: BTreeMap::from([
                    (
                        "OPENCODE_CONFIG_DIR".to_owned(),
                        config_dir.display().to_string(),
                    ),
                    ("OPENCODE_CONFIG_CONTENT".to_owned(), config_content),
                ]),
                cwd: request.workspace.to_path_buf(),
                cleanup_paths: vec![config_dir],
            })
        }
        ProviderKind::Codex => {
            require_live_opt_in(request.config)?;
            Ok(CommandSpec {
                program: chatcmd_runtime::resolve_executable("codex")
                    .display()
                    .to_string(),
                args: vec![
                    "exec".to_owned(),
                    "--model".to_owned(),
                    request.config.model.clone(),
                    prompt,
                ],
                env: BTreeMap::from([(
                    MOCK_ENDPOINT_ENV.to_owned(),
                    request.config.mcp_endpoint.clone(),
                )]),
                cwd: request.workspace.to_path_buf(),
                cleanup_paths: Vec::new(),
            })
        }
    }
}

/// Rust refuses multi-line arguments to `.cmd` shims. Prefer the packaged
/// executable when the npm shim layout is present; otherwise keep the resolved
/// program so the failure stays explicit.
fn opencode_program() -> String {
    #[cfg(windows)]
    if let Some(prefix) = npm_shim_directory() {
        let executable = prefix
            .join("node_modules")
            .join("@opencode")
            .join("cli")
            .join("bin")
            .join("opencode.exe");
        if executable.is_file() {
            return executable.display().to_string();
        }
    }
    chatcmd_runtime::resolve_executable("opencode")
        .display()
        .to_string()
}

#[cfg(windows)]
fn npm_shim_directory() -> Option<PathBuf> {
    let resolved = chatcmd_runtime::resolve_executable("opencode");
    resolved
        .parent()
        .filter(|parent| parent.join("opencode.cmd").is_file())
        .map(Path::to_path_buf)
}

/// Real model providers stay disabled in this phase even when configured.
fn require_live_opt_in(config: &LocalWorkerConfig) -> RuntimeResult<()> {
    if config.live_model_allowed {
        Ok(())
    } else {
        Err(RuntimeError::new(
            "local_worker_live_model_disabled",
            "real local worker model execution requires CHATCMD_LOCAL_WORKER_LIVE_MODEL=true",
        ))
    }
}

#[derive(Clone, Default)]
pub(crate) struct LocalWorkerSupervisor {
    workers: Arc<Mutex<HashMap<String, WorkerEntry>>>,
}

struct WorkerEntry {
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    #[cfg(windows)]
    job: Option<WindowsJob>,
}

impl LocalWorkerSupervisor {
    async fn spawn(&self, key: &str, spec: &CommandSpec) -> RuntimeResult<u32> {
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .envs(&spec.env)
            .current_dir(&spec.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|error| {
            RuntimeError::new(
                "local_worker_launch_failed",
                format!("local worker process could not start: {error}"),
            )
        })?;
        #[cfg(windows)]
        let job = match WindowsJob::create().and_then(|job| job.assign(&child).map(|()| job)) {
            Ok(job) => Some(job),
            Err(error) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(RuntimeError::new(
                    "local_worker_supervision_failed",
                    format!("local worker could not be placed in a job object: {error}"),
                ));
            }
        };
        let pid = child.id().unwrap_or_default();
        let (cancel, cancel_rx) = tokio::sync::oneshot::channel();
        let duplicate = {
            let mut workers = self
                .workers
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if workers.contains_key(key) {
                true
            } else {
                workers.insert(
                    key.to_owned(),
                    WorkerEntry {
                        cancel: Some(cancel),
                        #[cfg(windows)]
                        job,
                    },
                );
                false
            }
        };
        if duplicate {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(RuntimeError::new(
                "local_worker_duplicate",
                "a local worker is already running for this child task",
            ));
        }
        let workers = Arc::downgrade(&self.workers);
        let key_owned = key.to_owned();
        let cleanup_paths = spec.cleanup_paths.clone();
        tokio::spawn(async move {
            let mut child = child;
            tokio::select! {
                _ = child.wait() => {}
                _ = cancel_rx => {
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                }
            }
            for path in cleanup_paths {
                let _ = std::fs::remove_dir_all(path);
            }
            if let Some(workers) = Weak::upgrade(&workers) {
                workers
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&key_owned);
            }
        });
        Ok(pid)
    }

    fn contains(&self, key: &str) -> bool {
        self.workers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(key)
    }

    fn cancel(&self, key: &str) -> bool {
        let mut workers = self
            .workers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(entry) = workers.get_mut(key) else {
            return false;
        };
        #[cfg(windows)]
        if let Some(job) = &entry.job {
            job.terminate();
        }
        if let Some(cancel) = entry.cancel.take() {
            let _ = cancel.send(());
        }
        true
    }
}

#[cfg(windows)]
struct WindowsJob(windows_sys::Win32::Foundation::HANDLE);

// The raw handle is only used while holding the supervisor mutex. The handle is
// process-wide and is not tied to a thread.
#[cfg(windows)]
unsafe impl Send for WindowsJob {}
#[cfg(windows)]
unsafe impl Sync for WindowsJob {}

#[cfg(windows)]
impl WindowsJob {
    fn create() -> std::io::Result<Self> {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
        };
        // SAFETY: null attributes/name are documented defaults; the returned
        // handle is owned by this wrapper and closed exactly once in Drop.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .unwrap_or(u32::MAX),
            );
            if ok == 0 {
                let error = std::io::Error::last_os_error();
                CloseHandle(handle);
                return Err(error);
            }
            Ok(Self(handle))
        }
    }

    fn assign(&self, child: &tokio::process::Child) -> std::io::Result<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        // SAFETY: the child handle is valid while `child` is alive, and the job
        // handle is owned by `self`.
        let process = child
            .raw_handle()
            .ok_or_else(|| std::io::Error::other("local worker process handle is unavailable"))?;
        let ok = unsafe { AssignProcessToJobObject(self.0, process) };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn terminate(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: the job handle is owned and valid.
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsJob {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        // SAFETY: this wrapper owns the handle and closes it exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

impl RuntimeHost {
    pub(in crate::runtime_host) fn local_worker_requested(&self) -> bool {
        LocalWorkerConfig::requested_from_env()
    }

    pub(in crate::runtime_host) async fn request_local_worker(
        &self,
        parent_context: &OperationContext,
        registration: &Value,
        delegated_prompt: &str,
    ) -> RuntimeResult<Value> {
        let Some(config) = LocalWorkerConfig::from_env()? else {
            return Err(RuntimeError::new(
                "local_worker_disabled",
                "local worker execution is not enabled",
            ));
        };
        let subagent_id = registration
            .get("subagentId")
            .and_then(Value::as_str)
            .ok_or_else(|| RuntimeError::new("invalid_registration", "subagentId is required"))?;
        let child_task_id = registration
            .get("childTaskId")
            .and_then(Value::as_str)
            .ok_or_else(|| RuntimeError::new("invalid_registration", "childTaskId is required"))?;
        let child_turn_id = format!("turn-{subagent_id}");
        let workspace =
            sqlx::query_scalar::<_, Option<String>>("SELECT project_folder FROM tasks WHERE id=?")
                .bind(child_task_id)
                .fetch_one(self.repository.pool())
                .await
                .map_err(|_| {
                    RuntimeError::new("storage_error", "local worker workspace lookup failed")
                })?
                .map(PathBuf::from)
                .or_else(|| std::env::current_dir().ok())
                .ok_or_else(|| {
                    RuntimeError::new(
                        "local_worker_workspace_missing",
                        "no workspace for local worker",
                    )
                })?;
        let request = LocalWorkerRequest {
            subagent_id,
            child_task_id,
            child_turn_id: &child_turn_id,
            prompt: delegated_prompt,
            workspace: &workspace,
            config: &config,
        };
        let spec = match build_command(&request) {
            Ok(spec) => spec,
            Err(error) => {
                let _ = self
                    .fail_subagent_worker(child_task_id, &error.message)
                    .await;
                return Err(error);
            }
        };
        let pid = match self.local_workers.spawn(child_task_id, &spec).await {
            Ok(pid) => pid,
            Err(error) if error.code == "local_worker_duplicate" => {
                // Registration is idempotent; a repeated dispatch must not start
                // a second process or fail the already-running child.
                return Ok(json!({
                    "workerStarted": true,
                    "workerClaimed": false,
                    "status": "running",
                    "dispatchMode": "localWorker",
                    "existing": true,
                    "provider": config.provider.id(),
                    "requestedModel": config.model,
                    "childTaskId": child_task_id,
                    "childTurnId": child_turn_id,
                    "instruction": "A local worker already owns this child. Do not start another one; call agent_subagent_wait.",
                }));
            }
            Err(error) => {
                let _ = self
                    .fail_subagent_worker(child_task_id, &error.message)
                    .await;
                return Err(error);
            }
        };
        // Keep the child lease alive while the OS worker process exists, even if
        // the worker is reasoning without making MCP calls. The heartbeat stops
        // as soon as the supervisor no longer owns the process.
        let heartbeat_host = self.clone();
        let heartbeat_child = child_task_id.to_owned();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(10));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if !heartbeat_host.local_workers.contains(&heartbeat_child) {
                    break;
                }
                if let Err(error) = heartbeat_host.heartbeat_subagent(&heartbeat_child).await {
                    tracing::warn!(code = %error.code, "local worker lease heartbeat failed");
                    break;
                }
            }
        });
        self.record_diagnostic(DiagnosticEvent {
            event_key: &format!("local-worker-start:{subagent_id}:{pid}"),
            category: "AGENT_DISPATCH",
            severity: "info",
            component: "runtime",
            operation: "local_worker",
            error_code: None,
            outcome: "started",
            message: "local worker process started",
            task_id: Some(child_task_id),
            turn_id: Some(&child_turn_id),
            request_id: None,
            agent_id: Some(&parent_context.agent_id),
            execution_route: Some("localWorker"),
            retryable: None,
            details: Some(json!({
                "provider": config.provider.id(),
                "requestedModel": config.model,
                "processId": pid,
            })),
        });
        Ok(json!({
            "workerStarted": true,
            "workerClaimed": false,
            "status": "pending",
            "dispatchMode": "localWorker",
            "provider": config.provider.id(),
            "requestedModel": config.model,
            "childTaskId": child_task_id,
            "childTurnId": child_turn_id,
            "processId": pid,
            "instruction": "ChatCMD started a local worker process. Do not duplicate the delegated work. Call agent_subagent_wait until the child finishes or the lease expires.",
        }))
    }

    pub(in crate::runtime_host) fn cancel_local_worker(&self, child_task_id: &str) -> bool {
        self.local_workers.cancel(child_task_id)
    }
}

#[cfg(test)]
#[path = "local_worker_tests.rs"]
mod tests;
