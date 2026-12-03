//! Host configuration and current-revision ownership for custom MCP connections:
//! remote HTTPS, loopback HTTP and local commands (stdio). Import stays
//! inactive. Anonymous and local activation reuse the shared MCP runtime; OAuth
//! uses the shared SDK with revision-owned vault publication and cleanup, and a
//! local command's env values live in its own revision-owned vault entry.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use grain_core::mcp_connections::{
    parse_import_bundle, ConnectionDefinition, ConnectionLease, ConnectionRecord,
    ConnectionRegistry, RegistryError,
};
use grain_sdk::mcp::{McpAuthentication, McpConnection, McpHeaders, McpPublicOAuthClient};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, WebviewWindow};

use super::local;

#[derive(Default)]
pub struct State {
    registry: Mutex<Option<Arc<ConnectionRegistry>>>,
    operation: Mutex<()>,
    controls: Mutex<BTreeMap<String, RuntimeOwner>>,
}

#[derive(Clone)]
pub(super) struct RuntimeOwner {
    registry: Arc<ConnectionRegistry>,
    lease: ConnectionLease,
    control: Arc<super::session::Control>,
    provider_id: String,
}

static NO_HEADERS: McpHeaders = McpHeaders::new();

impl RuntimeOwner {
    pub(super) fn definition(&self) -> &McpConnection {
        self.lease.record().definition()
    }

    pub(super) fn headers(&self) -> &McpHeaders {
        match self.definition() {
            McpConnection::Remote { headers, .. } | McpConnection::LocalHttp { headers, .. } => {
                headers
            }
            McpConnection::Stdio { .. } => &NO_HEADERS,
        }
    }

    pub(super) fn oauth_client(&self) -> Option<&McpPublicOAuthClient> {
        match self.definition() {
            McpConnection::Remote { oauth_client, .. } => oauth_client.as_ref(),
            _ => None,
        }
    }

    pub(super) fn spec(&self) -> super::Provider<'_> {
        let (endpoint, registration, setup_url) = match self.definition() {
            McpConnection::Remote {
                url,
                authentication,
                ..
            } => (
                url.as_str(),
                match authentication {
                    McpAuthentication::None {} => super::Registration::Anonymous,
                    McpAuthentication::OAuth {} => super::Registration::Dynamic,
                },
                url.as_str(),
            ),
            McpConnection::LocalHttp { url, .. } => {
                (url.as_str(), super::Registration::LocalHttp, url.as_str())
            }
            McpConnection::Stdio { command, .. } => {
                (command.as_str(), super::Registration::Stdio, "")
            }
        };
        super::Provider {
            id: &self.provider_id,
            name: self.definition().name(),
            description: "Tools from this MCP server.",
            endpoint,
            registration,
            setup_url,
            bundled_preset: false,
            ownership: Some(self),
        }
    }

    pub(super) fn ticket(&self) -> super::session::Ticket {
        self.control.ticket()
    }

    fn enable_key(&self) -> String {
        self.lease.record().identity().vault_account().into_owned()
    }

    pub(super) fn account(&self) -> String {
        self.enable_key()
    }

    pub(super) fn current(&self) -> bool {
        self.registry.is_current(&self.lease)
    }

    pub(super) fn invalidate(&self, app: &AppHandle) -> Result<super::session::Ticket, String> {
        let state = app.try_state::<State>().ok_or("MCP storage unavailable")?;
        let _operation = state
            .operation
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?;
        if !self.current() {
            return Err(RegistryError::Conflict.to_string());
        }
        Ok(self.control.invalidate())
    }

    pub(super) fn enabled(&self, app: &AppHandle) -> bool {
        let settings = crate::settings::get_settings(app);
        settings.mcp_enabled_providers.contains(&self.enable_key()) && self.current()
    }

    fn stamp(&self) -> String {
        let record = self.lease.record();
        format!(
            "{:x}",
            Sha256::digest(format!(
                "{}:{}",
                record.identity().vault_account(),
                record.revision()
            ))
        )
    }

    pub(super) fn bind(&self, digest: &str) -> String {
        format!("{}:{digest}", self.stamp())
    }

    pub(super) fn unbind<'a>(&self, digest: &'a str) -> Result<&'a str, String> {
        let (stamp, digest) = digest.split_once(':').ok_or(super::session::CANCELLED)?;
        if stamp != self.stamp() {
            return Err(super::session::CANCELLED.into());
        }
        Ok(digest)
    }
}

impl State {
    fn owner(
        &self,
        registry: Arc<ConnectionRegistry>,
        lease: ConnectionLease,
    ) -> Result<RuntimeOwner, String> {
        if !registry.is_current(&lease) {
            return Err(RegistryError::Conflict.to_string());
        }
        let id = lease.record().identity().connection_id().to_string();
        let mut controls = self
            .controls
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?;
        if let Some(owner) = controls.get_mut(&id) {
            if owner.lease != lease {
                owner.control.invalidate();
                owner.lease = lease;
            }
            return Ok(owner.clone());
        }
        if controls.len() >= grain_core::mcp_connections::MAX_CONNECTIONS {
            return Err(RegistryError::Limit.to_string());
        }
        let owner = RuntimeOwner {
            registry,
            lease,
            control: super::session::Control::new(),
            provider_id: format!("configured-{id}"),
        };
        controls.insert(id, owner.clone());
        Ok(owner)
    }

    pub(super) fn resolve(
        &self,
        app: &AppHandle,
        id: &str,
    ) -> Result<(RuntimeOwner, super::session::Ticket), String> {
        let _operation = self
            .operation
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?;
        let registry = self.registry(app)?;
        let lease = registry.lease(id).map_err(|error| error.to_string())?;
        let owner = self.owner(registry, lease)?;
        // Metadata and cancellation generation are captured under the same
        // mutation lock. A delayed caller must never borrow a newer generation
        // for an older endpoint/account/revision snapshot.
        let ticket = owner.ticket();
        Ok((owner, ticket))
    }

    fn invalidate(&self, id: &str) -> Result<(), String> {
        if let Some(owner) = self
            .controls
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?
            .get(id)
        {
            owner.control.invalidate();
        }
        Ok(())
    }

    pub(crate) fn registry(&self, app: &AppHandle) -> Result<Arc<ConnectionRegistry>, String> {
        let mut slot = self
            .registry
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?;
        if let Some(registry) = &*slot {
            return Ok(registry.clone());
        }
        let context = app
            .try_state::<Arc<grain_core::AppContext>>()
            .ok_or("MCP connection storage is unavailable.")?;
        let registry = Arc::new(
            ConnectionRegistry::load(&context.data_dir).map_err(|error| error.to_string())?,
        );
        *slot = Some(registry.clone());
        Ok(registry)
    }
}

/// Host UI projection, deliberately omitting vault/account IDs, env values and
/// numeric u64 revisions (JavaScript numbers cannot represent all revisions).
#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionView {
    id: String,
    revision: String,
    /// `remote`, `local-http` or `stdio`.
    transport: String,
    name: String,
    url: String,
    authentication: String,
    headers: McpHeaders,
    oauth_client: Option<McpPublicOAuthClient>,
    command: Option<String>,
    args: Vec<String>,
    cwd: Option<String>,
    /// Names of the env values held in the vault; the values never leave Rust.
    env_keys: Vec<String>,
    runtime: local::LocalMcpRuntime,
    state: String,
}

impl From<ConnectionRecord> for ConnectionView {
    fn from(record: ConnectionRecord) -> Self {
        let id = record.identity().connection_id().to_string();
        let definition = record.definition();
        let mut view = Self {
            runtime: local::supervisor().status(&format!("configured-{id}")),
            id,
            revision: record.revision().to_string(),
            transport: definition.transport_kind().into(),
            name: definition.name().into(),
            url: String::new(),
            authentication: "none".into(),
            headers: McpHeaders::new(),
            oauth_client: None,
            command: None,
            args: Vec::new(),
            cwd: None,
            env_keys: Vec::new(),
            state: "inactive".into(),
        };
        match definition {
            McpConnection::Remote {
                url,
                authentication,
                headers,
                oauth_client,
                ..
            } => {
                view.url = url.clone();
                view.headers = headers.clone();
                view.oauth_client = oauth_client.clone();
                if matches!(authentication, McpAuthentication::OAuth {}) {
                    view.authentication = "oauth".into();
                }
            }
            McpConnection::LocalHttp { url, headers, .. } => {
                view.url = url.clone();
                view.headers = headers.clone();
            }
            McpConnection::Stdio {
                command,
                args,
                cwd,
                env_keys,
                ..
            } => {
                view.command = Some(command.clone());
                view.args = args.clone();
                view.cwd = cwd.clone();
                view.env_keys = env_keys.clone();
            }
        }
        view
    }
}

fn view(
    app: &AppHandle,
    registry: &ConnectionRegistry,
    record: ConnectionRecord,
) -> ConnectionView {
    let settings = crate::settings::get_settings(app);
    let enabled = settings
        .mcp_enabled_providers
        .iter()
        .any(|key| key == record.identity().vault_account().as_ref())
        && registry
            .lease(record.identity().connection_id())
            .is_ok_and(|lease| registry.is_current(&lease));
    let mut result = ConnectionView::from(record);
    if enabled {
        result.state = "enabled".into();
    }
    result
}

fn prune_enabled(app: &AppHandle, id: &str, keep: Option<&str>) -> Result<(), String> {
    let context = app
        .try_state::<Arc<grain_core::AppContext>>()
        .ok_or("Application context unavailable")?;
    let prefix = account_prefix(app, id)?;
    context
        .update_settings(|settings| {
            settings
                .mcp_enabled_providers
                .retain(|key| !key.starts_with(&prefix) || keep == Some(key.as_str()));
        })
        .map_err(|_| {
            "Could not update configured MCP enablement. Reload before trying again.".into()
        })
}

fn is_oauth(record: &ConnectionRecord) -> bool {
    matches!(
        record.definition(),
        McpConnection::Remote {
            authentication: McpAuthentication::OAuth {},
            ..
        }
    )
}

fn retire_account(record: &ConnectionRecord) -> Result<(), String> {
    if let McpConnection::Stdio { .. } = record.definition() {
        return local::delete_env_sync(&record.identity().vault_account()).map_err(|_| {
            "Could not clear the local command's saved values. Metadata was preserved; reload and retry cleanup.".into()
        });
    }
    retire_with(record, |service, account| {
        super::delete_vault_entry(service, account).map_err(|_| ())
    })
}

fn prune_client_ids(app: &AppHandle, id: &str) -> Result<(), String> {
    let context = app
        .try_state::<Arc<grain_core::AppContext>>()
        .ok_or("Application context unavailable")?;
    let prefix = account_prefix(app, id)?;
    context
        .update_settings(|settings| {
            settings
                .mcp_oauth_client_ids
                .retain(|key, _| !key.starts_with(&prefix));
        })
        .map_err(|_| "Could not remove configured MCP client metadata. Reload and retry.".into())
}

fn account_prefix(app: &AppHandle, id: &str) -> Result<String, String> {
    let state = app.try_state::<State>().ok_or("MCP storage unavailable")?;
    let lease = state
        .registry(app)?
        .lease(id)
        .map_err(|error| error.to_string())?;
    let account = lease.record().identity().vault_account();
    let (prefix, _) = account
        .rsplit_once(':')
        .ok_or("Invalid MCP account ownership")?;
    Ok(format!("{prefix}:"))
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_set_client_credentials(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
    client_id: String,
    client_secret: String,
) -> Result<(), String> {
    guard(&window)?;
    let (owner, ticket) = expected_owner(&app, &id, &expected_revision)?;
    super::set_client_credentials_flow(
        &app,
        super::RuntimeProvider::Configured(Box::new(owner), ticket),
        client_id,
        client_secret,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_clear_client_credentials(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<(), String> {
    guard(&window)?;
    let view_app = app.clone();
    storage(app, move |state, registry| {
        let lease = expected_lease(registry, &id, &expected_revision)?;
        if !is_oauth(lease.record()) {
            return Err("This server has no OAuth client to configure.".into());
        }
        if !registry.is_current(&lease) {
            return Err(RegistryError::Conflict.to_string());
        }
        state.invalidate(&id)?;
        prune_enabled(&view_app, &id, None)?;
        retire_account(lease.record())?;
        prune_client_ids(&view_app, &id)
    })
    .await
}

fn retire_with(
    record: &ConnectionRecord,
    mut delete: impl FnMut(&str, &str) -> Result<(), ()>,
) -> Result<(), String> {
    if !is_oauth(record) {
        return Ok(());
    }
    let account = record.identity().vault_account();
    let mut failed = false;
    for service in [
        super::VAULT_SERVICE,
        super::CLIENT_SECRET_SERVICE,
        super::CLIENT_REGISTRATION_SERVICE,
    ] {
        failed |= delete(service, &account).is_err();
    }
    if failed {
        Err("Could not retire the configured MCP account. Metadata was preserved; reload and retry cleanup.".into())
    } else {
        Ok(())
    }
}

fn expected_owner(
    app: &AppHandle,
    id: &str,
    expected: &str,
) -> Result<(RuntimeOwner, super::session::Ticket), String> {
    let state = app.try_state::<State>().ok_or("MCP storage unavailable")?;
    let resolved = state.resolve(app, id)?;
    if resolved.0.lease.record().revision() != revision(expected)? {
        return Err(RegistryError::Conflict.to_string());
    }
    Ok(resolved)
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_connect(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<(), String> {
    guard(&window)?;
    let (owner, ticket) = expected_owner(&app, &id, &expected_revision)?;
    if !owner.current() {
        return Err("This MCP connection is revoked or no longer available.".into());
    }
    super::connect_flow(
        &app,
        &window,
        super::RuntimeProvider::Configured(Box::new(owner), ticket),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_status(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<super::McpProviderStatus, String> {
    guard(&window)?;
    let (owner, ticket) = expected_owner(&app, &id, &expected_revision)?;
    let item = owner.spec();
    let required = super::requires_account(&item);
    let stored = if required {
        use rmcp::transport::auth::CredentialStore;
        let store = super::VaultCredentialStore {
            account: owner.account(),
            ticket: ticket.clone(),
            _operation: None,
            current: Some(owner.clone()),
        };
        Some(store.load().await)
    } else {
        None
    };
    let observation = ticket.recovery();
    ticket.commit(|| {
        if !owner.current() {
            return Err(RegistryError::Conflict.to_string());
        }
        let connected = stored.as_ref().is_some_and(|result| {
            result.as_ref().is_ok_and(|value| {
                value
                    .as_ref()
                    .is_some_and(|value| value.token_response.is_some())
            })
        });
        let state = if item.registration == super::Registration::Stdio {
            // A local command has no account; show whether it is running.
            let runtime = local::supervisor().status(item.id);
            if runtime.running {
                "running"
            } else if runtime.last_error.is_some() {
                "error"
            } else {
                "idle"
            }
        } else if item.registration == super::Registration::LocalHttp {
            "local"
        } else if !required {
            "anonymous"
        } else if stored.as_ref().is_some_and(Result::is_err) {
            "unavailable"
        } else if let Some(recovery) = observation {
            recovery.state()
        } else if connected {
            "stored"
        } else {
            "disconnected"
        };
        Ok(super::McpProviderStatus {
            id: item.id.into(),
            name: item.name.into(),
            description: item.description.into(),
            endpoint: item.endpoint.into(),
            setup_url: item.setup_url.into(),
            requires_client_credentials: super::preregistered(&app, &item)
                && super::package_client(&app, &item).is_none(),
            client_id_configured: super::provider_client_id(&app, &item).is_some(),
            connected,
            enabled: (!required || connected) && owner.enabled(&app),
            state: state.into(),
        })
    })?
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_disconnect(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<(), String> {
    use rmcp::transport::auth::CredentialStore;
    guard(&window)?;
    let (owner, _) = expected_owner(&app, &id, &expected_revision)?;
    if !super::requires_account(&owner.spec()) {
        return Err("This server has no account to disconnect.".into());
    }
    let ticket = owner.invalidate(&app)?;
    let result = tokio::time::timeout(
        super::OPERATION_TIMEOUT,
        ticket.run(async {
            let operation = ticket.acquire().await?;
            ticket.commit(|| {
                if !owner.current() {
                    return Err(RegistryError::Conflict.to_string());
                }
                prune_enabled(&app, &id, None)
            })??;
            super::VaultCredentialStore::for_provider(&owner.spec(), &ticket, &operation)
                .clear()
                .await
                .map_err(|error| error.to_string())?;
            super::forget_tool_cache(&app, &owner.spec()).await;
            Ok(())
        }),
    )
    .await;
    if !matches!(&result, Ok(Ok(Ok(())))) {
        ticket.invalidate_if_current();
    }
    result.map_err(|_| "Configured MCP disconnect timed out".to_string())??
}

fn revision(value: &str) -> Result<u64, String> {
    let parsed = value
        .parse::<u64>()
        .map_err(|_| RegistryError::Conflict.to_string())?;
    if parsed == 0 || parsed.to_string() != value {
        return Err(RegistryError::Conflict.to_string());
    }
    Ok(parsed)
}

pub(crate) fn expected_lease(
    registry: &ConnectionRegistry,
    id: &str,
    expected: &str,
) -> Result<ConnectionLease, String> {
    let expected = revision(expected)?;
    let lease = registry.lease(id).map_err(|error| error.to_string())?;
    if lease.record().revision() != expected {
        return Err(RegistryError::Conflict.to_string());
    }
    Ok(lease)
}

fn guard(window: &WebviewWindow) -> Result<(), String> {
    crate::grain_commands::require_main_window(window)
}

async fn storage<T: Send + 'static>(
    app: AppHandle,
    operation: impl FnOnce(&State, &Arc<ConnectionRegistry>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    // Registry disk I/O and its bounded publication retry never block the UI.
    tokio::task::spawn_blocking(move || {
        let state = app
            .try_state::<State>()
            .ok_or("MCP connection storage is unavailable.")?;
        // Serialize the command's mutation and returned view as one host unit.
        let _operation = state
            .operation
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?;
        let registry = state.registry(&app)?;
        operation(&state, &registry)
    })
    .await
    .map_err(|_| "MCP connection storage operation failed.".to_string())?
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connections_list(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Vec<ConnectionView>, String> {
    guard(&window)?;
    let view_app = app.clone();
    storage(app, move |_, registry| {
        registry
            .list()
            .map(|records| {
                records
                    .into_iter()
                    .map(|record| view(&view_app, registry, record))
                    .collect()
            })
            .map_err(|error| error.to_string())
    })
    .await
}

/// Env values are accepted only for names the local command declares.
fn checked_env(
    definition: &ConnectionDefinition,
    env: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    if env.is_empty() {
        return Ok(env);
    }
    let McpConnection::Stdio { env_keys, .. } = definition.definition() else {
        return Err("Only local commands take environment values.".into());
    };
    if env.keys().any(|key| !env_keys.contains(key)) {
        return Err("Each environment value needs a matching variable name.".into());
    }
    grain_core::mcp::validate_env_map(&env).map_err(|error| error.to_string())?;
    Ok(env)
}

fn insert_with_env(
    registry: &ConnectionRegistry,
    definition: ConnectionDefinition,
    env: &BTreeMap<String, String>,
) -> Result<ConnectionRecord, String> {
    let record = registry
        .insert(definition)
        .map_err(|error| error.to_string())?;
    if !env.is_empty() {
        if let Err(error) = local::write_env_sync(&record.identity().vault_account(), env) {
            // Never keep a command whose saved values did not reach the vault.
            if let Ok(lease) = registry.lease(record.identity().connection_id()) {
                let _ = registry.remove(&lease);
            }
            return Err(error);
        }
    }
    Ok(record)
}

/// Adds one connection in Grain's own format. `env` carries a local command's
/// values, which go to the OS vault, never to the registry file.
#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_import(
    app: AppHandle,
    window: WebviewWindow,
    definition_json: String,
    env: BTreeMap<String, String>,
) -> Result<ConnectionView, String> {
    guard(&window)?;
    let definition = ConnectionDefinition::parse(definition_json.as_bytes())
        .map_err(|error| error.to_string())?;
    let env = checked_env(&definition, env)?;
    storage(app, move |_, registry| {
        insert_with_env(registry, definition, &env).map(Into::into)
    })
    .await
}

/// Adds every server from a pasted Claude Desktop, Cursor or VS Code config.
#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_import_bundle(
    app: AppHandle,
    window: WebviewWindow,
    config_json: String,
) -> Result<Vec<ConnectionView>, String> {
    guard(&window)?;
    let bundle = parse_import_bundle(config_json.as_bytes()).map_err(|error| error.to_string())?;
    storage(app, move |_, registry| {
        let existing = registry.list().map_err(|error| error.to_string())?.len();
        if existing + bundle.len() > grain_core::mcp_connections::MAX_CONNECTIONS {
            return Err(RegistryError::Limit.to_string());
        }
        bundle
            .into_iter()
            .map(|item| insert_with_env(registry, item.definition, &item.env).map(Into::into))
            .collect()
    })
    .await
}

/// Edits one connection. For a local command, `env` holds only the values the
/// user typed; stored values for names that remain are kept.
#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_replace(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
    definition_json: String,
    env: BTreeMap<String, String>,
) -> Result<ConnectionView, String> {
    guard(&window)?;
    let definition = ConnectionDefinition::parse(definition_json.as_bytes())
        .map_err(|error| error.to_string())?;
    let env = checked_env(&definition, env)?;
    let view_app = app.clone();
    storage(app, move |state, registry| {
        let lease = expected_lease(registry, &id, &expected_revision)?;
        let changed = lease.record().definition() != definition.definition();
        if changed && lease.record().revision() == u64::MAX {
            return Err(RegistryError::RevisionExhausted.to_string());
        }
        if changed || !env.is_empty() {
            state.invalidate(&id)?;
            local::supervisor().stop(&format!("configured-{id}"));
        }
        // Read the old values before any retirement removes them.
        let (stored, carried) = match (lease.record().definition(), definition.definition()) {
            (McpConnection::Stdio { .. }, McpConnection::Stdio { env_keys, .. }) => {
                let stored = local::read_env_sync(&lease.record().identity().vault_account())?;
                let mut carried = stored.clone();
                carried.extend(env.clone());
                carried.retain(|key, _| env_keys.contains(key));
                (stored, carried)
            }
            _ => (BTreeMap::new(), env.clone()),
        };
        let account_changed = grain_core::mcp::account_binding_changed(
            lease.record().definition(),
            definition.definition(),
        );
        if account_changed {
            if !registry.is_current(&lease) {
                return Err(RegistryError::Conflict.to_string());
            }
            // Disable and clean the old account BEFORE publishing a new identity.
            // A failed cleanup preserves metadata/identity for a safe retry.
            prune_enabled(&view_app, &id, None)?;
            retire_account(lease.record())?;
            prune_client_ids(&view_app, &id)?;
        }
        let retired = registry
            .replace(&lease, definition)
            .map_err(|error| error.to_string())?;
        let record = registry
            .lease(&id)
            .map_err(|error| error.to_string())?
            .record()
            .clone();
        if retired.is_some() {
            prune_enabled(
                &view_app,
                &id,
                Some(record.identity().vault_account().as_ref()),
            )?;
        }
        if matches!(record.definition(), McpConnection::Stdio { .. })
            && (account_changed || carried != stored)
        {
            local::write_env_sync(&record.identity().vault_account(), &carried)?;
        }
        Ok(view(&view_app, registry, record))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_remove(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<(), String> {
    guard(&window)?;
    let view_app = app.clone();
    storage(app, move |state, registry| {
        let lease = expected_lease(registry, &id, &expected_revision)?;
        if !registry.is_current(&lease) {
            return Err(RegistryError::Conflict.to_string());
        }
        state.invalidate(&id)?;
        local::supervisor().forget(&format!("configured-{id}"));
        prune_enabled(&view_app, &id, None)?;
        super::tool_cache::clear_blocking(
            &view_app,
            lease.record().identity().vault_account().as_ref(),
        );
        retire_account(lease.record())?;
        prune_client_ids(&view_app, &id)?;
        registry.remove(&lease).map_err(|error| error.to_string())?;
        state
            .controls
            .lock()
            .map_err(|_| RegistryError::InvalidState.to_string())?
            .remove(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_set_enabled(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
    enabled: bool,
) -> Result<(), String> {
    guard(&window)?;
    let context = app
        .try_state::<Arc<grain_core::AppContext>>()
        .ok_or("Application context is unavailable.")?
        .inner()
        .clone();
    storage(app, move |state, registry| {
        let lease = expected_lease(registry, &id, &expected_revision)?;
        let owner = state.owner(registry.clone(), lease)?;
        if enabled && !owner.current() {
            return Err("This MCP connection is revoked or no longer available.".into());
        }
        if enabled
            && super::requires_account(&owner.spec())
            && super::read_credentials_sync(&owner.account())
                .map_err(|error| error.to_string())?
                .is_none_or(|stored| stored.token_response.is_none())
        {
            return Err("Connect this configured MCP account before enabling it.".into());
        }
        owner.control.invalidate();
        if !enabled {
            local::supervisor().stop(&owner.provider_id);
        }
        context
            .update_settings(|settings| {
                let key = owner.enable_key();
                // Only exact account ownership can enable this destination. Neither
                // raw record IDs nor old account keys can activate an edited URL.
                settings.mcp_enabled_providers.retain(|value| value != &key);
                if enabled {
                    settings.mcp_enabled_providers.push(key);
                    settings.mcp_enabled_providers.sort();
                    settings.mcp_enabled_providers.dedup();
                }
            })
            .map_err(|error| error.to_string())
    })
    .await
}

/// Discovers the connection's tools now and returns how many it offers. Works
/// before the connection is switched on, so a server can be checked first.
#[tauri::command]
#[specta::specta]
pub async fn mcp_connection_test(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    expected_revision: String,
) -> Result<u32, String> {
    guard(&window)?;
    let (owner, _) = expected_owner(&app, &id, &expected_revision)?;
    let tools = super::test_tools(&app, &owner.provider_id).await?;
    Ok(tools.tools.len() as u32)
}

pub(super) fn directory(
    app: &AppHandle,
) -> Vec<grain_core::capability_index::ExtensionDirectoryEntry> {
    let Ok(records) = (|| {
        let state = app.try_state::<State>().ok_or("MCP storage unavailable")?;
        let _operation = state
            .operation
            .lock()
            .map_err(|_| "MCP storage unavailable")?;
        let registry = state.registry(app)?;
        let records = registry.list().map_err(|error| error.to_string())?;
        if let Some(record) = records.first() {
            let lease = registry
                .lease(record.identity().connection_id())
                .map_err(|error| error.to_string())?;
            if !registry.is_current(&lease) {
                return Err(RegistryError::Conflict.to_string());
            }
        }
        Ok::<_, String>(records)
    })() else {
        return Vec::new();
    };
    let settings = crate::settings::get_settings(app);
    records
        .into_iter()
        .filter(|record| {
            settings
                .mcp_enabled_providers
                .iter()
                .any(|key| key == record.identity().vault_account().as_ref())
        })
        .map(
            |record| grain_core::capability_index::ExtensionDirectoryEntry {
                extension_id: format!("mcp.configured-{}", record.identity().connection_id()),
                name: record.definition().name().into(),
                description: "Tools from this MCP server.".into(),
                action_count: 1,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_metadata_change_denies_vault_io_without_a_generation_notification() {
        let data = tempfile::tempdir().unwrap();
        let registry = Arc::new(ConnectionRegistry::load(data.path()).unwrap());
        let input = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Account","url":"https://server.example.com/mcp","authentication":{"type":"oauth"}}"#).unwrap();
        let record = registry.insert(input).unwrap();
        let lease = registry.lease(record.identity().connection_id()).unwrap();
        let state = State::default();
        let owner = state.owner(registry.clone(), lease.clone()).unwrap();
        let ticket = owner.ticket();
        let store = super::super::VaultCredentialStore {
            account: owner.account(),
            ticket: ticket.clone(),
            _operation: None,
            current: Some(owner),
        };
        let changed = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Changed","url":"https://other.example.com/mcp","authentication":{"type":"oauth"}}"#).unwrap();
        registry.replace(&lease, changed).unwrap();
        assert!(
            ticket.commit(|| ()).is_ok(),
            "No in-process invalidation occurred"
        );
        let mut executed = false;
        assert!(store
            .commit(|| {
                executed = true;
                Ok(())
            })
            .is_err());
        assert!(!executed, "Stale account performed vault IO");
    }

    #[test]
    fn retirement_checks_all_three_exact_owned_keys_and_reports_partial_failure() {
        let data = tempfile::tempdir().unwrap();
        let registry = ConnectionRegistry::load(data.path()).unwrap();
        let record = registry.insert(ConnectionDefinition::parse(br#"{"transport":"remote","name":"Account","url":"https://server.example.com/mcp","authentication":{"type":"oauth"}}"#).unwrap()).unwrap();
        let expected = record.identity().vault_account();
        let mut services = Vec::new();
        assert!(retire_with(&record, |service, account| {
            assert_eq!(account, expected);
            services.push(service.to_string());
            if services.len() == 1 {
                Err(())
            } else {
                Ok(())
            }
        })
        .is_err());
        assert_eq!(services.len(), 3);
        assert!(services.contains(&super::super::VAULT_SERVICE.to_string()));
        let anonymous = registry.insert(ConnectionDefinition::parse(br#"{"transport":"remote","name":"Anonymous","url":"https://server.example.com/mcp","authentication":{"type":"none"}}"#).unwrap()).unwrap();
        assert!(retire_with(&anonymous, |_, _| panic!(
            "Anonymous metadata touched the vault"
        ))
        .is_ok());
    }

    #[test]
    fn revisions_round_trip_beyond_javascript_precision_without_aliases() {
        for value in [1, 9_007_199_254_740_993, u64::MAX] {
            assert_eq!(revision(&value.to_string()).unwrap(), value);
        }
        for value in ["", "0", "01", "+1", " 1", "1.0", "18446744073709551616"] {
            assert!(revision(value).is_err(), "{value}");
        }
    }

    #[test]
    fn owner_stamps_separate_identical_servers_and_follow_revision_changes() {
        let data = tempfile::tempdir().unwrap();
        let registry = Arc::new(ConnectionRegistry::load(data.path()).unwrap());
        let definition = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Server","url":"https://server.example.com/mcp","authentication":{"type":"none"}}"#).unwrap();
        let first = registry.insert(definition.clone()).unwrap();
        let second = registry.insert(definition).unwrap();
        let state = State::default();
        let lease = registry.lease(first.identity().connection_id()).unwrap();
        let one = state.owner(registry.clone(), lease.clone()).unwrap();
        let two = state
            .owner(
                registry.clone(),
                registry.lease(second.identity().connection_id()).unwrap(),
            )
            .unwrap();
        let approval = one.bind("same-tools");
        assert!(two.unbind(&approval).is_err());
        assert_eq!(one.unbind(&approval).unwrap(), "same-tools");
        let ticket = one.ticket();
        let old_generation = ticket.bind_digest(&approval);
        let renamed = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Renamed","url":"https://server.example.com/mcp","authentication":{"type":"none"}}"#).unwrap();
        registry.replace(&lease, renamed).unwrap();
        let current = state
            .owner(
                registry.clone(),
                registry.lease(first.identity().connection_id()).unwrap(),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&one.control, &current.control));
        assert!(current.unbind(&approval).is_err());
        assert!(current.ticket().unbind_digest(&old_generation).is_err());
        assert!(ticket.commit(|| ()).is_err());
        assert_eq!(current.spec().name, "Renamed");
        assert_eq!(state.controls.lock().unwrap().len(), 2);
    }

    #[test]
    fn copied_spec_and_enable_key_cannot_follow_a_destination_account_rotation() {
        let data = tempfile::tempdir().unwrap();
        let registry = Arc::new(ConnectionRegistry::load(data.path()).unwrap());
        let definition = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Server","url":"https://server.example.com/mcp","authentication":{"type":"none"}}"#).unwrap();
        let record = registry.insert(definition).unwrap();
        let state = State::default();
        let lease = registry.lease(record.identity().connection_id()).unwrap();
        let old = state.owner(registry.clone(), lease.clone()).unwrap();
        let replacement = ConnectionDefinition::parse(br#"{"transport":"remote","name":"Server","url":"https://other.example.com/mcp","authentication":{"type":"oauth"}}"#).unwrap();
        registry.replace(&lease, replacement).unwrap();
        let next = state
            .owner(
                registry.clone(),
                registry.lease(record.identity().connection_id()).unwrap(),
            )
            .unwrap();
        assert_ne!(old.enable_key(), next.enable_key());
        assert_eq!(old.spec().endpoint, "https://server.example.com/mcp");
        assert_eq!(next.spec().endpoint, "https://other.example.com/mcp");
        assert!(matches!(
            old.spec().registration,
            super::super::Registration::Anonymous
        ));
        assert!(matches!(
            next.spec().registration,
            super::super::Registration::Dynamic
        ));
        assert!(!registry.is_current(&old.lease));
    }
}
