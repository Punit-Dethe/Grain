//! [GRAIN] Local stdio MCP runtime. A server process starts on first use, stays
//! warm while the Agent uses it and stops after an idle period, so an unused
//! connection holds no process or memory. Env values live only in the OS
//! credential vault; the registry keeps their names.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{CommandWrap, KillOnDrop};
#[cfg(windows)]
use process_wrap::tokio::{CommandWrapper, JobObject};
use rmcp::model::ProtocolVersion;
use rmcp::service::{Peer, RoleClient};
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde::Serialize;
use specta::Type;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::{vault_parts, SdkService, CLEANUP_TIMEOUT};

pub(super) const ENV_SERVICE: &str = "com.grain.mcp.local-env";
const IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const STDERR_LINES: usize = 20;
const STDERR_LINE_BYTES: usize = 512;

// ---------------------------------------------------------------------------
// Env values in the OS credential vault: one JSON map per connection account.

struct EnvVault;

impl vault_parts::Io for EnvVault {
    fn get(&mut self, account: &str) -> Result<Option<Vec<u8>>, String> {
        match super::credential_entry(ENV_SERVICE, account).and_then(|entry| entry.get_secret()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("OS credential vault read failed: {error}")),
        }
    }

    fn set(&mut self, account: &str, value: &[u8]) -> Result<(), String> {
        super::credential_entry(ENV_SERVICE, account)
            .and_then(|entry| entry.set_secret(value))
            .map_err(|error| format!("OS credential vault write failed: {error}"))
    }

    fn delete(&mut self, account: &str) -> Result<(), String> {
        match super::credential_entry(ENV_SERVICE, account)
            .and_then(|entry| entry.delete_credential())
        {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("OS credential vault delete failed: {error}")),
        }
    }
}

pub(super) fn read_env_sync(account: &str) -> Result<BTreeMap<String, String>, String> {
    let Some(bytes) = vault_parts::read(&mut EnvVault, account)? else {
        return Ok(BTreeMap::new());
    };
    let env: BTreeMap<String, String> = serde_json::from_slice(&bytes)
        .map_err(|_| "Stored local MCP environment values are invalid.".to_string())?;
    grain_core::mcp::validate_env_map(&env).map_err(|error| error.to_string())?;
    Ok(env)
}

/// An empty map removes the entry.
pub(super) fn write_env_sync(account: &str, env: &BTreeMap<String, String>) -> Result<(), String> {
    grain_core::mcp::validate_env_map(env).map_err(|error| error.to_string())?;
    if env.is_empty() {
        return vault_parts::delete(&mut EnvVault, account);
    }
    let bytes = serde_json::to_vec(env)
        .map_err(|_| "Could not encode local MCP environment values.".to_string())?;
    let generation = uuid::Uuid::new_v4().simple().to_string();
    vault_parts::write(&mut EnvVault, account, &bytes, &generation)
}

pub(super) fn delete_env_sync(account: &str) -> Result<(), String> {
    vault_parts::delete(&mut EnvVault, account)
}

async fn read_env(account: String) -> Result<BTreeMap<String, String>, String> {
    tokio::task::spawn_blocking(move || read_env_sync(&account))
        .await
        .map_err(|_| "Local MCP environment read failed.".to_string())?
}

// ---------------------------------------------------------------------------
// Process supervisor

/// What the Extensions page shows for a local command connection.
#[derive(Clone, Debug, Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalMcpRuntime {
    pub running: bool,
    /// Why the last start failed, with the server's last stderr lines.
    pub last_error: Option<String>,
}

pub(super) struct LaunchSpec {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
}

struct Entry {
    id: u64,
    /// Connection revision stamp: an edited definition never reuses a child.
    binding: String,
    service: SdkService,
    last_used: Arc<Mutex<Instant>>,
}

pub(super) struct Supervisor {
    idle: Duration,
    entries: Mutex<HashMap<String, Entry>>,
    errors: Mutex<HashMap<String, String>>,
    next_id: AtomicU64,
}

pub(super) fn supervisor() -> &'static Arc<Supervisor> {
    static SUPERVISOR: OnceLock<Arc<Supervisor>> = OnceLock::new();
    SUPERVISOR.get_or_init(|| Arc::new(Supervisor::new(IDLE_TIMEOUT)))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Supervisor {
    fn new(idle: Duration) -> Self {
        Self {
            idle,
            entries: Mutex::new(HashMap::new()),
            errors: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// The warm server for this connection revision, or a freshly started one.
    /// Callers hold the connection's operation lease, so starts never race.
    pub(super) async fn acquire(
        self: &Arc<Self>,
        provider_id: &str,
        binding: &str,
        spec: LaunchSpec,
        deadline: tokio::time::Instant,
    ) -> Result<Peer<RoleClient>, String> {
        let stale = {
            let mut entries = lock(&self.entries);
            match entries.get(provider_id) {
                Some(entry) if entry.binding == binding && !entry.service.is_closed() => {
                    *lock(&entry.last_used) = Instant::now();
                    return Ok(entry.service.peer().clone());
                }
                _ => entries.remove(provider_id),
            }
        };
        if let Some(entry) = stale {
            shutdown(entry).await;
        }
        let started = start(&spec, deadline).await;
        let service = match started {
            Ok(service) => service,
            Err(message) => {
                lock(&self.errors).insert(provider_id.into(), message.clone());
                return Err(message);
            }
        };
        lock(&self.errors).remove(provider_id);
        let peer = service.peer().clone();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let last_used = Arc::new(Mutex::new(Instant::now()));
        let replaced = lock(&self.entries).insert(
            provider_id.into(),
            Entry {
                id,
                binding: binding.into(),
                service,
                last_used: last_used.clone(),
            },
        );
        if let Some(entry) = replaced {
            shutdown(entry).await;
        }
        self.reap_when_idle(provider_id.into(), id, last_used);
        Ok(peer)
    }

    fn reap_when_idle(
        self: &Arc<Self>,
        provider_id: String,
        id: u64,
        last_used: Arc<Mutex<Instant>>,
    ) {
        let supervisor = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let idle_for = lock(&last_used).elapsed();
                if idle_for < supervisor.idle {
                    tokio::time::sleep(supervisor.idle - idle_for).await;
                    continue;
                }
                let evicted = {
                    let mut entries = lock(&supervisor.entries);
                    match entries.get(&provider_id) {
                        Some(entry) if entry.id == id => entries.remove(&provider_id),
                        // Replaced or stopped already; this reaper is done.
                        _ => None,
                    }
                };
                if let Some(entry) = evicted {
                    log::info!("[GRAIN] Stopping idle local MCP {provider_id}");
                    shutdown(entry).await;
                }
                return;
            }
        });
    }

    pub(super) fn touch(&self, provider_id: &str) {
        if let Some(entry) = lock(&self.entries).get(provider_id) {
            *lock(&entry.last_used) = Instant::now();
        }
    }

    /// Stops the server now (switched off, edited or removed).
    pub(super) fn stop(&self, provider_id: &str) {
        let removed = lock(&self.entries).remove(provider_id);
        if let Some(entry) = removed {
            tauri::async_runtime::spawn(shutdown(entry));
        }
    }

    pub(super) fn forget(&self, provider_id: &str) {
        self.stop(provider_id);
        lock(&self.errors).remove(provider_id);
    }

    pub(super) fn status(&self, provider_id: &str) -> LocalMcpRuntime {
        LocalMcpRuntime {
            running: lock(&self.entries)
                .get(provider_id)
                .is_some_and(|entry| !entry.service.is_closed()),
            last_error: lock(&self.errors).get(provider_id).cloned(),
        }
    }
}

async fn shutdown(entry: Entry) {
    let mut service = entry.service;
    let _ = service.close_with_timeout(CLEANUP_TIMEOUT).await;
}

/// App exit: dropping each service kills its process tree (JobObject on
/// Windows, process group elsewhere, both with kill-on-drop).
pub(crate) fn stop_at_exit() {
    let supervisor = supervisor();
    let drained: Vec<Entry> = lock(&supervisor.entries).drain().map(|(_, e)| e).collect();
    for entry in drained {
        entry.service.cancellation_token().cancel();
    }
}

/// Starts one connection's server and opens its MCP session.
pub(super) async fn open(
    item: &super::Provider<'_>,
    binding: &str,
    deadline: tokio::time::Instant,
) -> Result<Peer<RoleClient>, String> {
    let Some(grain_sdk::mcp::McpConnection::Stdio {
        command,
        args,
        cwd,
        env_keys,
        ..
    }) = item.ownership.map(|owner| owner.definition())
    else {
        return Err("This MCP connection is not a local command.".into());
    };
    let mut env = read_env(super::provider_account(item)).await?;
    // Only names declared on the current definition reach the process.
    env.retain(|key, _| env_keys.contains(key));
    let spec = LaunchSpec {
        command: command.clone(),
        args: args.clone(),
        cwd: cwd.clone(),
        env,
    };
    supervisor().acquire(item.id, binding, spec, deadline).await
}

/// Sets `CREATE_NO_WINDOW` alongside the `CREATE_SUSPENDED` that `JobObject`
/// needs. process-wrap's own `CreationFlags` takes a `windows` 0.62 type and
/// Grain builds against 0.61, so this wrapper is registered after `JobObject`.
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
struct NoWindowWithJob;

#[cfg(windows)]
impl CommandWrapper for NoWindowWithJob {
    fn pre_spawn(
        &mut self,
        command: &mut tokio::process::Command,
        _core: &CommandWrap,
    ) -> std::io::Result<()> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        Ok(())
    }
}

async fn start(spec: &LaunchSpec, deadline: tokio::time::Instant) -> Result<SdkService, String> {
    let program = resolve_executable(&spec.command)?;
    if let Some(cwd) = &spec.cwd {
        if !Path::new(cwd).is_dir() {
            return Err(format!("Working folder does not exist: {cwd}"));
        }
    }
    let mut wrap = CommandWrap::with_new(&program, |command| {
        command.args(&spec.args).envs(&spec.env);
        if let Some(cwd) = &spec.cwd {
            command.current_dir(cwd);
        }
    });
    #[cfg(windows)]
    wrap.wrap(JobObject).wrap(NoWindowWithJob);
    #[cfg(unix)]
    wrap.wrap(ProcessGroup::leader());
    wrap.wrap(KillOnDrop);

    let (child, stderr) = TokioChildProcess::builder(wrap)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start `{}`: {error}", spec.command))?;
    // Keep the last few stderr lines for a useful start error. The reader ends
    // with the process.
    let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
    if let Some(stderr) = stderr {
        let tail = tail.clone();
        tauri::async_runtime::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut line = line.trim_end().to_owned();
                if line.is_empty() {
                    continue;
                }
                if line.len() > STDERR_LINE_BYTES {
                    let mut end = STDERR_LINE_BYTES;
                    while !line.is_char_boundary(end) {
                        end -= 1;
                    }
                    line.truncate(end);
                    line.push('…');
                }
                let mut tail = lock(&tail);
                if tail.len() == STDERR_LINES {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });
    }
    let info = super::client_info().with_protocol_version(ProtocolVersion::V_2025_11_25);
    let failure = match tokio::time::timeout_at(
        deadline,
        info.serve_with_lifecycle(child, ClientLifecycleMode::Initialize),
    )
    .await
    {
        Ok(Ok(service)) => return Ok(service),
        Ok(Err(error)) => format!(
            "`{}` did not complete the MCP handshake: {error}",
            spec.command
        ),
        Err(_) => format!("`{}` took too long to start.", spec.command),
    };
    let tail = lock(&tail);
    let skip = tail.len().saturating_sub(3);
    let lines: Vec<&str> = tail.iter().skip(skip).map(String::as_str).collect();
    if lines.is_empty() {
        Err(failure)
    } else {
        Err(format!("{failure}\n{}", lines.join("\n")))
    }
}

/// Finds a command without a shell. On Windows `PATHEXT` is honoured, so `npx`
/// resolves to `npx.cmd`.
fn resolve_executable(command: &str) -> Result<PathBuf, String> {
    let path = Path::new(command);
    if command.contains(['/', '\\']) || path.is_absolute() {
        return with_pathext(path)
            .ok_or_else(|| format!("`{command}` was not found. Check the path."));
    }
    if let Some(found) = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .find_map(|dir| with_pathext(&dir.join(command)))
    {
        return Ok(found);
    }
    let lower = command.to_ascii_lowercase();
    Err(match lower.strip_suffix(".exe").unwrap_or(&lower) {
        "npx" | "node" | "npm" => {
            "Node.js was not found. Install it from nodejs.org, then try again.".into()
        }
        "uvx" | "uv" => "uv was not found. Install it from astral.sh/uv, then try again.".into(),
        "python" | "python3" => "Python was not found. Install it, then try again.".into(),
        _ => format!("`{command}` was not found on PATH."),
    })
}

fn with_pathext(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    #[cfg(windows)]
    if path.extension().is_none() {
        let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        for ext in exts.split(';').filter(|ext| !ext.is_empty()) {
            let mut candidate = path.as_os_str().to_os_string();
            candidate.push(ext);
            let candidate = PathBuf::from(candidate);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_commands_explain_what_to_install() {
        assert!(resolve_executable("grain_missing_bin_12345")
            .unwrap_err()
            .contains("not found on PATH"));
        assert!(resolve_executable("npx-grain-missing").is_err());
        assert!(resolve_executable("C:/no/such/dir/tool").is_err());
        #[cfg(windows)]
        assert!(resolve_executable("cmd").unwrap().is_file());
    }

    #[tokio::test]
    async fn failed_start_is_recorded_and_leaves_nothing_running() {
        let supervisor = Arc::new(Supervisor::new(Duration::from_millis(200)));
        let spec = LaunchSpec {
            command: "grain_missing_bin_12345".into(),
            args: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        assert!(supervisor.acquire("p", "b1", spec, deadline).await.is_err());
        let status = supervisor.status("p");
        assert!(!status.running);
        assert!(status.last_error.is_some());
        supervisor.forget("p");
        assert!(supervisor.status("p").last_error.is_none());
    }

    /// Spawns the workspace's own `grain-recall-mcp` when it has been built.
    #[tokio::test]
    async fn warm_server_is_reused_then_reaped_when_idle() {
        let exe = if cfg!(windows) {
            "grain-recall-mcp.exe"
        } else {
            "grain-recall-mcp"
        };
        let Some(server) = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent()?.parent().map(|dir| dir.join(exe)))
            .filter(|path| path.is_file())
        else {
            return;
        };
        let data = tempfile::tempdir().unwrap();
        std::fs::write(data.path().join("recall-mcp-enabled"), b"1").unwrap();
        let supervisor = Arc::new(Supervisor::new(Duration::from_millis(300)));
        let spec = || LaunchSpec {
            command: server.to_string_lossy().into_owned(),
            args: vec![
                "--data-dir".into(),
                data.path().to_string_lossy().into_owned(),
            ],
            cwd: None,
            env: BTreeMap::new(),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let peer = supervisor
            .acquire("p", "b1", spec(), deadline)
            .await
            .unwrap();
        assert!(!peer.list_tools(None).await.unwrap().tools.is_empty());
        let again = supervisor
            .acquire("p", "b1", spec(), deadline)
            .await
            .unwrap();
        assert!(again.list_tools(None).await.is_ok());
        assert!(supervisor.status("p").running);
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert!(
            !supervisor.status("p").running,
            "idle reaper stops the server"
        );
        supervisor
            .acquire("p", "b1", spec(), deadline)
            .await
            .unwrap();
        supervisor.stop("p");
        assert!(!supervisor.status("p").running);
    }
}
