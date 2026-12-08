use super::*;
use crate::{OperationContext, PolicyContext, ShellSignal, TimelineEvent};
use portable_pty::PtySize;
use std::{collections::BTreeMap, time::Duration};

impl ShellRuntime {
    pub async fn signal(
        &self,
        context: &OperationContext,
        session_id: &str,
        signal: ShellSignal,
    ) -> RuntimeResult<()> {
        let _permit = self.permit(&context.agent_id, 1, 64 * 1024)?;
        let tracker =
            self.operation_tracker(context, Duration::from_secs(30), None, Some(16), None);
        tracker.set_phase("signallingShell");
        tracker.checkpoint()?;
        let session = self.session(session_id)?;
        let bytes: &[u8] = match signal {
            ShellSignal::CtrlC => b"\x03",
            ShellSignal::CtrlBreak => b"\x1c",
            ShellSignal::Eof => {
                if cfg!(windows) {
                    b"\x1a"
                } else {
                    b"\x04"
                }
            }
        };
        tracker.consume_write_bytes(u64::try_from(bytes.len()).unwrap_or(u64::MAX))?;
        let mut writer = session.writer.lock().map_err(lock_error)?;
        writer
            .as_mut()
            .ok_or_else(|| RuntimeError::new("session_closed", "terminal input is closed"))?
            .write_all(bytes)
            .map_err(io_error)?;
        tracker.checkpoint()?;
        self.emit(context, "completed", None);
        Ok(())
    }

    pub async fn resize(
        &self,
        session_id: &str,
        columns: u16,
        rows: u16,
    ) -> RuntimeResult<ShellSessionInfo> {
        let context = OperationContext::new("shell-resize-compat", "shell-system", "shell_resize");
        self.resize_with_context(&context, session_id, columns, rows)
            .await
    }

    pub async fn resize_with_context(
        &self,
        context: &OperationContext,
        session_id: &str,
        columns: u16,
        rows: u16,
    ) -> RuntimeResult<ShellSessionInfo> {
        let _permit = self.permit(&context.agent_id, 1, 64 * 1024)?;
        let tracker = self.operation_tracker(context, Duration::from_secs(30), None, None, None);
        tracker.set_phase("resizingShell");
        tracker.checkpoint()?;
        let session = self.session(session_id)?;
        let columns = columns.clamp(1, 500);
        let rows = rows.clamp(1, 300);
        session
            .master
            .lock()
            .map_err(lock_error)?
            .resize(PtySize {
                rows,
                cols: columns,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(pty_error)?;
        session.columns.store(columns, Ordering::Release);
        session.rows.store(rows, Ordering::Release);
        tracker.checkpoint()?;
        session_info(&session)
    }

    pub async fn close(
        &self,
        context: &OperationContext,
        session_id: &str,
        force: bool,
    ) -> RuntimeResult<()> {
        let _permit = self.permit(&context.agent_id, 1, 64 * 1024)?;
        let tracker =
            self.operation_tracker(context, Duration::from_secs(30), None, Some(16), None);
        tracker.set_phase("closingShell");
        tracker.checkpoint()?;
        if force {
            self.inner
                .policy
                .authorize(&PolicyContext {
                    agent_id: context.agent_id.clone(),
                    tool_name: "shell_close".into(),
                    root: None,
                    destructive: true,
                })
                .await?;
        }
        let session = self.session(session_id)?;
        if force {
            kill_tree(&session)?;
        } else if let Ok(mut writer) = session.writer.lock()
            && let Some(writer) = writer.as_mut()
        {
            let _ = writer.write_all(if cfg!(windows) { b"exit\r" } else { b"exit\n" });
            let _ = writer.flush();
        }
        tracker.checkpoint()?;
        retire_session(&self.inner, session_id)?;
        self.emit(context, "completed", None);
        Ok(())
    }

    pub async fn list(&self) -> RuntimeResult<Vec<ShellSessionInfo>> {
        let sessions: Vec<_> = self
            .inner
            .sessions
            .lock()
            .map_err(lock_error)?
            .values()
            .cloned()
            .collect();
        sessions.iter().map(session_info).collect()
    }

    pub async fn inspect(&self, session_id: &str) -> RuntimeResult<ShellSessionInfo> {
        session_info(&self.session(session_id)?)
    }

    pub(super) fn session(&self, id: &str) -> RuntimeResult<Arc<Session>> {
        find_session(&self.inner, id)
    }
    pub(super) fn cached(&self, request_id: &str) -> RuntimeResult<Option<serde_json::Value>> {
        Ok(self
            .inner
            .completed_requests
            .lock()
            .map_err(lock_error)?
            .get(request_id)
            .cloned())
    }
    pub(super) fn begin_request(&self, request_id: &str) -> RuntimeResult<RequestGuard> {
        if request_id.is_empty() {
            return Err(RuntimeError::new(
                "request_id_required",
                "request id cannot be empty",
            ));
        }
        let mut requests = self.inner.in_flight_requests.lock().map_err(lock_error)?;
        if !requests.insert(request_id.to_owned()) {
            return Err(RuntimeError::busy("duplicate request is still in progress"));
        }
        Ok(RequestGuard {
            inner: self.inner.clone(),
            request_id: request_id.to_owned(),
        })
    }
    pub(super) fn store_cached<T: serde::Serialize>(
        &self,
        request_id: &str,
        value: &T,
    ) -> RuntimeResult<()> {
        let mut completed = self.inner.completed_requests.lock().map_err(lock_error)?;
        if completed.len() >= 4096 {
            completed.clear();
        }
        completed.insert(
            request_id.into(),
            serde_json::to_value(value)
                .map_err(|error| RuntimeError::new("serialization_failed", error.to_string()))?,
        );
        Ok(())
    }
    pub(super) fn emit(&self, context: &OperationContext, status: &str, message: Option<String>) {
        self.inner.events.emit(TimelineEvent {
            event_type: "runtime_operation".into(),
            request_id: Some(context.request_id.clone()),
            task_id: context.task_id.clone(),
            turn_id: context.turn_id.clone(),
            tool_name: Some(context.tool_name.clone()),
            status: status.into(),
            message: message.map(|value| redact(&value)),
            metadata: BTreeMap::new(),
        });
    }
}

pub(super) struct RequestGuard {
    inner: Arc<ShellRuntimeInner>,
    request_id: String,
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        if let Ok(mut requests) = self.inner.in_flight_requests.lock() {
            requests.remove(&self.request_id);
        }
    }
}
