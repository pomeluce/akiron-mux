use std::fmt;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::redaction::redact_text;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);
pub const DEFAULT_MAX_OUTPUT: usize = 256 * 1024;

#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken
{
    pub fn new() -> Self
    {
        Self::default()
    }

    pub fn cancel(&self)
    {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool
    {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
pub struct CommandSpec
{
    pub program: String,
    pub args: Vec<String>,
    pub timeout: Duration,
    pub max_output: usize,
    pub cwd: Option<PathBuf>,
    pub cancel: Option<CancelToken>,
}

impl CommandSpec
{
    pub fn new(program: impl Into<String>) -> Self
    {
        Self {
            program: program.into(),
            args: Vec::new(),
            timeout: DEFAULT_TIMEOUT,
            max_output: DEFAULT_MAX_OUTPUT,
            cwd: None,
            cancel: None,
        }
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self
    {
        self.timeout = timeout;
        self
    }

    pub fn max_output(mut self, max_output: usize) -> Self
    {
        self.max_output = max_output;
        self
    }

    pub fn cwd(mut self, cwd: impl Into<PathBuf>) -> Self
    {
        self.cwd = Some(cwd.into());
        self
    }

    pub fn cancel(mut self, cancel: CancelToken) -> Self
    {
        self.cancel = Some(cancel);
        self
    }
}

impl fmt::Debug for CommandSpec
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("CommandSpec")
            .field("program", &self.program)
            .field("argument_count", &self.args.len())
            .field("timeout", &self.timeout)
            .field("cwd", &self.cwd)
            .finish()
    }
}

#[derive(Clone)]
pub struct CommandOutput
{
    pub status: Option<i32>,
    pub stdout: String,
    pub stdout_bytes: Vec<u8>,
    pub stderr: String,
    pub stderr_bytes: Vec<u8>,
    pub truncated: bool,
}

impl CommandOutput
{
    pub fn success(&self) -> bool
    {
        self.status == Some(0)
    }

    pub fn ensure_success(&self, target: &str, stage: &str) -> crate::core::Result<()>
    {
        if self.success() {
            return Ok(());
        }
        let message = if self.stderr.trim().is_empty() {
            format!("exit status {:?}", self.status)
        } else {
            redact_text(self.stderr.trim())
        };
        Err(crate::core::error::Error::Command {
            target: target.to_owned(),
            stage: stage.to_owned(),
            message,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError
{
    #[error("command {0} was not found")]
    NotFound(String),
    #[error("command {stage} timed out after {seconds} seconds")]
    Timeout
    {
        stage: String, seconds: u64
    },
    #[error("command {stage} was cancelled")]
    Cancelled
    {
        stage: String
    },
    #[error("could not run {stage}: {message}")]
    Io
    {
        stage: String, message: String
    },
}

pub trait CommandRunner: Send + Sync
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>;
}

#[derive(Debug, Default, Clone)]
pub struct LocalCommandRunner;

impl CommandRunner for LocalCommandRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        let stage = spec.program.clone();
        if spec.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(CommandError::Cancelled { stage });
        }
        let mut command = Command::new(&spec.program);
        command.args(&spec.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(cwd) = &spec.cwd {
            command.current_dir(cwd);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                CommandError::NotFound(spec.program.clone())
            } else {
                CommandError::Io {
                    stage: stage.clone(),
                    message: error.to_string(),
                }
            }
        })?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let max_output = spec.max_output;
        let stdout_reader = std::thread::spawn(move || read_limited(stdout, max_output));
        let stderr_reader = std::thread::spawn(move || read_limited(stderr, max_output));

        let deadline = Instant::now().checked_add(spec.timeout);
        let status = loop {
            if spec.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
                terminate(&mut child);
                drop(stdout_reader);
                drop(stderr_reader);
                return Err(CommandError::Cancelled { stage });
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => {
                    terminate(&mut child);
                    drop(stdout_reader);
                    drop(stderr_reader);
                    return Err(CommandError::Io {
                        stage,
                        message: error.to_string(),
                    });
                }
            }
            if deadline.is_some_and(|limit| Instant::now() >= limit) {
                terminate(&mut child);
                drop(stdout_reader);
                drop(stderr_reader);
                return Err(CommandError::Timeout {
                    stage,
                    seconds: spec.timeout.as_secs(),
                });
            }
            std::thread::sleep(Duration::from_millis(10));
        };

        let (stdout_bytes, stdout_truncated) = stdout_reader
            .join()
            .map_err(|_| CommandError::Io {
                stage: stage.clone(),
                message: "stdout reader failed".to_owned(),
            })?
            .map_err(|error| CommandError::Io {
                stage: stage.clone(),
                message: error.to_string(),
            })?;
        let (stderr_bytes, stderr_truncated) = stderr_reader
            .join()
            .map_err(|_| CommandError::Io {
                stage: stage.clone(),
                message: "stderr reader failed".to_owned(),
            })?
            .map_err(|error| CommandError::Io {
                stage: stage.clone(),
                message: error.to_string(),
            })?;

        Ok(CommandOutput {
            status: status.code(),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stdout_bytes,
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
            stderr_bytes,
            truncated: stdout_truncated || stderr_truncated,
        })
    }
}

fn read_limited<R: Read + Send + 'static>(reader: Option<R>, max_output: usize) -> std::io::Result<(Vec<u8>, bool)>
{
    let Some(mut reader) = reader else {
        return Ok((Vec::new(), false));
    };
    let mut buffer = Vec::with_capacity(4096.min(max_output));
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let remaining = max_output.saturating_sub(buffer.len());
        if remaining == 0 {
            truncated = true;
            continue;
        }
        let take = read.min(remaining);
        buffer.extend_from_slice(&chunk[..take]);
        if take < read {
            truncated = true;
        }
    }
    Ok((buffer, truncated))
}

fn terminate(child: &mut Child)
{
    #[cfg(unix)]
    {
        // Child was spawned in its own process group (`process_group(0)`): signal the whole group
        // directly via `libc::kill` so subshells / helper descendants don't linger holding pipes (`C3`).
        let pid = child.id();
        if pid > 1 && pid <= libc::pid_t::MAX as u32 {
            // SAFETY: child has not been waited yet and owns its own process group (`pgid == pid > 1`).
            unsafe {
                libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
pub mod tests
{
    use super::*;

    #[derive(Default)]
    pub struct FakeRunner
    {
        pub outputs: std::sync::Mutex<std::collections::VecDeque<(CommandSpec, std::result::Result<CommandOutput, CommandError>)>>,
        pub calls: std::sync::Mutex<Vec<CommandSpec>>,
    }

    impl FakeRunner
    {
        pub fn push(&self, result: std::result::Result<CommandOutput, CommandError>)
        {
            self.outputs.lock().unwrap().push_back((CommandSpec::new("fake"), result));
        }

        pub fn push_success(&self, stdout: &str)
        {
            self.push(Ok(CommandOutput {
                status: Some(0),
                stdout: stdout.to_owned(),
                stdout_bytes: stdout.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: Vec::new(),
                truncated: false,
            }));
        }
    }

    impl CommandRunner for FakeRunner
    {
        fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
        {
            self.calls.lock().unwrap().push(spec.clone());
            self.outputs.lock().unwrap().pop_front().map(|(_, result)| result).unwrap_or_else(|| {
                Ok(CommandOutput {
                    status: Some(0),
                    stdout: String::new(),
                    stdout_bytes: Vec::new(),
                    stderr: String::new(),
                    stderr_bytes: Vec::new(),
                    truncated: false,
                })
            })
        }
    }

    #[test]
    fn ensure_success_redacts_secrets_and_runner_handles_truncation_and_cancel()
    {
        let err_out = CommandOutput {
            status: Some(1),
            stdout: String::new(),
            stdout_bytes: Vec::new(),
            stderr: "Authorization: Bearer super-secret-jwt".to_owned(),
            stderr_bytes: Vec::new(),
            truncated: false,
        };
        let msg = err_out.ensure_success("local", "probe").unwrap_err().to_string();
        assert!(!msg.contains("super-secret-jwt"));

        let cancel = CancelToken::new();
        cancel.cancel();
        let runner = LocalCommandRunner;
        #[cfg(not(windows))]
        let res = runner.run(&CommandSpec::new("/bin/sh").args(["-c", "sleep 2"]).cancel(cancel));
        #[cfg(windows)]
        let res = runner.run(&CommandSpec::new("cmd").args(["/C", "ping -n 3 127.0.0.1"]).cancel(cancel));
        assert!(matches!(res, Err(CommandError::Cancelled { .. })));

        #[cfg(not(windows))]
        {
            let truncated = runner.run(&CommandSpec::new("/bin/sh").args(["-c", "printf '0123456789'"]).max_output(4)).unwrap();
            assert!(truncated.truncated);
            assert_eq!(truncated.stdout, "0123");
        }
    }
}
