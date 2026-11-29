/* eslint-disable i18next/no-literal-string -- extension UI copy follows the current untranslated Extensions surface. */
import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import { Globe, Plus, Server, Terminal, X } from "lucide-react";
import {
  commands,
  type ConnectionView,
  type McpProviderStatus,
} from "@/bindings";
import { signInCancelled, unwrapResult } from "./extensionRuntime";
import "./mcp-presets.css";
import "./mcp-connections.css";

type Connection = ConnectionView;
type AccountStatus = Pick<
  McpProviderStatus,
  "connected" | "enabled" | "state" | "client_id_configured"
>;
type Row = Connection & { account?: AccountStatus; statusError?: string };
type Transport = "stdio" | "local-http" | "remote";
/** `stored`: the vault already holds a value; a blank field keeps it. */
type EnvRow = { key: string; value: string; stored: boolean };
type Draft = {
  transport: Transport;
  name: string;
  url: string;
  authentication: string;
  command: string;
  /** One argument per line, so quotes and spaces need no escaping. */
  args: string;
  cwd: string;
  env: EnvRow[];
};

const TRANSPORTS: { value: Transport; label: string; hint: string }[] = [
  {
    value: "stdio",
    label: "Local command",
    hint: "Runs a program on this PC, such as npx or uvx.",
  },
  {
    value: "local-http",
    label: "Local URL",
    hint: "A server already running on this PC at localhost.",
  },
  {
    value: "remote",
    label: "Remote URL",
    hint: "An HTTPS server on the internet, using Streamable HTTP.",
  },
];

const CONFIG_EXAMPLE = `{
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "C:\\\\Notes"]
    }
  }
}`;

const owner = (row: Connection) => [row.id, row.revision] as const;
const cancelSignIn = (row: Connection) =>
  commands.mcpCancelSignIn("configured-" + row.id).then(unwrapResult);

const emptyDraft = (): Draft => ({
  transport: "stdio",
  name: "",
  url: "",
  authentication: "oauth",
  command: "",
  args: "",
  cwd: "",
  env: [],
});

const draftFrom = (row: Connection): Draft => ({
  transport: row.transport as Transport,
  name: row.name,
  url: row.url,
  authentication: row.authentication,
  command: row.command ?? "",
  args: row.args.join("\n"),
  cwd: row.cwd ?? "",
  env: row.envKeys.map((key) => ({ key, value: "", stored: true })),
});

/** Grain's definition JSON plus the env values typed in this form. Headers and
 * the OAuth client are kept from the edited row; the form does not change them. */
function definitionOf(draft: Draft, row: Connection | null) {
  const name = draft.name.trim();
  const kept = row?.transport === draft.transport ? row : null;
  const headers =
    kept && Object.keys(kept.headers).length ? { headers: kept.headers } : {};
  if (draft.transport === "stdio") {
    const envKeys = draft.env.map((item) => item.key.trim()).filter(Boolean);
    const env = Object.fromEntries(
      draft.env
        .filter((item) => item.key.trim() && item.value)
        .map((item) => [item.key.trim(), item.value]),
    );
    const definition = {
      transport: "stdio",
      name,
      command: draft.command.trim(),
      args: draft.args.split(/\r?\n/).filter((arg) => arg.trim()),
      ...(draft.cwd.trim() ? { cwd: draft.cwd.trim() } : {}),
      ...(envKeys.length ? { envKeys } : {}),
    };
    return { json: JSON.stringify(definition), env };
  }
  const definition =
    draft.transport === "local-http"
      ? { transport: "local-http", name, url: draft.url.trim(), ...headers }
      : {
          transport: "remote",
          name,
          url: draft.url.trim(),
          authentication: { type: draft.authentication },
          ...headers,
          ...(kept?.oauthClient && draft.authentication === "oauth"
            ? { oauthClient: kept.oauthClient }
            : {}),
        };
  return { json: JSON.stringify(definition), env: {} };
}

/** Display only: the command as a person would type it. */
const commandLine = (row: Connection) =>
  [row.command ?? "", ...row.args]
    .map((part) => (/\s/.test(part) ? `"${part}"` : part))
    .join(" ");

const TransportIcon = ({ transport }: { transport: string }) =>
  transport === "stdio" ? (
    <Terminal size={17} />
  ) : transport === "local-http" ? (
    <Server size={17} />
  ) : (
    <Globe size={17} />
  );

function statusText(row: Row): string {
  if (row.statusError) return row.statusError;
  const switched = row.account?.enabled
    ? "Enabled"
    : row.account
      ? "Disabled"
      : "Status unavailable";
  if (row.transport === "stdio") {
    const runtime = row.runtime.lastError
      ? `Could not start: ${row.runtime.lastError.split("\n")[0]}`
      : row.runtime.running
        ? "Running"
        : "Starts when the Agent needs it";
    return `${runtime} · ${switched}`;
  }
  if (row.transport === "local-http") return `Runs on this PC · ${switched}`;
  if (row.account?.connected) return switched;
  const account =
    row.authentication === "none"
      ? "No account needed"
      : row.account?.state === "needs_client_credentials" ||
          row.account?.state === "disconnected"
        ? "Sign in to connect your account"
        : (row.account?.state.replace(/_/g, " ") ?? "");
  return `${account} · ${switched}`;
}

export function McpConnections({
  query,
  header,
  toolbar,
  actions,
  children,
}: {
  query: string;
  /** Page title block; it shares a row with "Add custom MCP" and stays fixed while the page scrolls. */
  header?: ReactNode;
  /** Page-wide actions placed before "Add custom MCP". */
  actions?: ReactNode;
  /** Fixed row under the title (search and page-wide actions). */
  toolbar?: ReactNode;
  children: (customConnections: ReactNode) => ReactNode;
}) {
  const titleId = useId();
  const [rows, setRows] = useState<Row[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [connecting, setConnecting] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [editing, setEditing] = useState<Connection | null>(null);
  const [adding, setAdding] = useState(false);
  const [pasting, setPasting] = useState(false);
  const [config, setConfig] = useState("");
  const [draft, setDraft] = useState<Draft>(emptyDraft);
  const [removing, setRemoving] = useState<string | null>(null);
  const [trusting, setTrusting] = useState<string | null>(null);
  const [tests, setTests] = useState<
    Record<string, { ok: boolean; text: string }>
  >({});
  const live = useRef(false);
  const request = useRef(0);
  const active = useRef(false);
  const pendingSignIn = useRef<Connection | null>(null);
  const cancelActive = useRef(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLButtonElement | null>(null);
  const confirmButton = useRef<HTMLButtonElement | null>(null);

  const patch = (change: Partial<Draft>) =>
    setDraft((current) => ({ ...current, ...change }));
  const patchEnv = (index: number, change: Partial<EnvRow>) =>
    setDraft((current) => ({
      ...current,
      env: current.env.map((item, at) =>
        at === index ? { ...item, ...change } : item,
      ),
    }));

  useEffect(() => {
    if (removing || trusting) confirmButton.current?.focus();
  }, [removing, trusting]);

  useEffect(() => {
    if (!adding && !removing && !trusting && !busy && returnFocus.current) {
      const target = returnFocus.current;
      returnFocus.current = null;
      (target.isConnected ? target : addButton.current)?.focus();
    }
  }, [adding, removing, trusting, busy]);

  const refresh = useCallback(async () => {
    const serial = ++request.current;
    const records = unwrapResult(await commands.mcpConnectionsList());
    const next = await Promise.all(
      records.map(async (row): Promise<Row> => {
        try {
          return {
            ...row,
            account: unwrapResult(
              await commands.mcpConnectionStatus(...owner(row)),
            ),
          };
        } catch (reason) {
          return { ...row, statusError: String(reason) };
        }
      }),
    );
    if (live.current && serial === request.current) setRows(next);
  }, []);

  useEffect(() => {
    live.current = true;
    void refresh()
      .catch((reason) => live.current && setError(String(reason)))
      .finally(() => live.current && setLoading(false));
    return () => {
      live.current = false;
      request.current++;
      const pending = pendingSignIn.current;
      if (pending) void cancelSignIn(pending).catch(() => {});
    };
  }, [refresh]);

  const run = async (id: string, action: () => Promise<unknown>) => {
    if (active.current) return;
    active.current = true;
    setBusy(id);
    setError(null);
    try {
      await action();
    } catch (reason) {
      if (live.current) setError(String(reason));
    } finally {
      if (live.current) {
        await refresh().catch(
          (reason) =>
            live.current && setError((current) => current ?? String(reason)),
        );
        if (live.current) setBusy(null);
      }
      active.current = false;
    }
  };

  const connect = (row: Connection) =>
    void run(row.id, async () => {
      pendingSignIn.current = row;
      setConnecting(row.id);
      try {
        unwrapResult(await commands.mcpConnectionConnect(...owner(row)));
      } catch (reason) {
        if (!signInCancelled(reason)) throw reason;
      } finally {
        pendingSignIn.current = null;
        if (live.current) setConnecting(null);
      }
    });

  const cancel = async (row: Connection) => {
    if (cancelActive.current) return;
    cancelActive.current = true;
    setCancelling(true);
    try {
      await cancelSignIn(row);
    } catch (reason) {
      if (live.current) setError(String(reason));
    } finally {
      cancelActive.current = false;
      if (live.current) setCancelling(false);
    }
  };

  const setEnabled = (row: Connection, enabled: boolean) =>
    void run(row.id, async () => {
      unwrapResult(
        await commands.mcpConnectionSetEnabled(...owner(row), enabled),
      );
      if (live.current) setTrusting(null);
    });

  const test = (row: Connection) =>
    void run(row.id, async () => {
      let result: { ok: boolean; text: string };
      try {
        const count = unwrapResult(
          await commands.mcpConnectionTest(...owner(row)),
        );
        result = {
          ok: true,
          text: `Works · ${count} tool${count === 1 ? "" : "s"}`,
        };
      } catch (reason) {
        result = { ok: false, text: String(reason) };
      }
      if (live.current)
        setTests((current) => ({ ...current, [row.id]: result }));
    });

  const openForm = (row: Connection | null, trigger: HTMLButtonElement) => {
    returnFocus.current = trigger;
    setEditing(row);
    setAdding(true);
    setPasting(false);
    setConfig("");
    setDraft(row ? draftFrom(row) : emptyDraft());
    setError(null);
  };

  const save = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void run("form", async () => {
      if (pasting) {
        unwrapResult(await commands.mcpConnectionImportBundle(config));
      } else {
        const { json, env } = definitionOf(draft, editing);
        unwrapResult(
          await (editing
            ? commands.mcpConnectionReplace(...owner(editing), json, env)
            : commands.mcpConnectionImport(json, env)),
        );
      }
      if (live.current) setAdding(false);
    });
  };

  const saveClient = (event: FormEvent<HTMLFormElement>, row: Connection) => {
    event.preventDefault();
    if (active.current) return;
    const data = new FormData(event.currentTarget);
    const clientId = String(data.get("clientId") ?? "");
    const clientSecret = String(data.get("clientSecret") ?? "");
    event.currentTarget.reset();
    void run(row.id, () =>
      commands
        .mcpConnectionSetClientCredentials(
          ...owner(row),
          clientId,
          clientSecret,
        )
        .then(unwrapResult),
    );
  };

  const matching = rows.filter((row) =>
    `${row.name} ${row.url} ${row.command ?? ""}`
      .toLowerCase()
      .includes(query.toLowerCase().trim()),
  );
  const kind = TRANSPORTS.find((item) => item.value === draft.transport);
  const disabled = busy !== null;

  return (
    <>
      <div className="extensions-head">
        <div className="ext-page-head">
          {header}
          <div className="ext-head-actions">
            {actions}
            <button
              ref={addButton}
              type="button"
              className="button"
              disabled={disabled || adding}
              onClick={(event) => openForm(null, event.currentTarget)}
            >
              <Plus size={15} aria-hidden="true" />
              Add custom MCP
            </button>
          </div>
        </div>
        {toolbar}
      </div>
      {error && (
        <p className="extension-inline-error mcp-custom-error" role="alert">
          {error}
        </p>
      )}
      {adding && (
        <form
          className="mcp-connection-form mcp-inline-form"
          onSubmit={save}
          aria-label={editing ? "Edit MCP connection" : "Add an MCP connection"}
        >
          <div className="mcp-form-heading">
            <h3>
              {editing ? `Edit ${editing.name}` : "Add an MCP connection"}
            </h3>
            {!editing && (
              <button
                type="button"
                className="button ghost"
                disabled={disabled}
                onClick={() => {
                  setPasting(!pasting);
                  setError(null);
                }}
              >
                {pasting ? "Fill in a form instead" : "Paste a config instead"}
              </button>
            )}
          </div>
          {pasting ? (
            <label>
              Config from Claude Desktop, Cursor or VS Code
              <textarea
                required
                autoFocus
                rows={9}
                maxLength={65536}
                spellCheck={false}
                placeholder={CONFIG_EXAMPLE}
                value={config}
                disabled={disabled}
                onChange={(event) => setConfig(event.target.value)}
              />
              <small>
                Paste the whole "mcpServers" block. Every server in it is added,
                switched off. Values under "env" go to the system vault.
              </small>
            </label>
          ) : (
            <>
              <label>
                Type
                <select
                  value={draft.transport}
                  disabled={disabled}
                  onChange={(event) =>
                    patch({ transport: event.target.value as Transport })
                  }
                >
                  {TRANSPORTS.map((item) => (
                    <option key={item.value} value={item.value}>
                      {item.label}
                    </option>
                  ))}
                </select>
                <small>{kind?.hint}</small>
              </label>
              <label>
                Name
                <input
                  required
                  value={draft.name}
                  placeholder="e.g. Team tools"
                  maxLength={120}
                  autoFocus
                  disabled={disabled}
                  onChange={(event) => patch({ name: event.target.value })}
                />
              </label>
              {draft.transport === "stdio" ? (
                <>
                  <label>
                    Command
                    <input
                      required
                      value={draft.command}
                      placeholder="npx"
                      spellCheck={false}
                      disabled={disabled}
                      onChange={(event) =>
                        patch({ command: event.target.value })
                      }
                    />
                  </label>
                  <label>
                    Arguments
                    <textarea
                      rows={3}
                      value={draft.args}
                      placeholder={"-y\n@modelcontextprotocol/server-memory"}
                      spellCheck={false}
                      disabled={disabled}
                      onChange={(event) => patch({ args: event.target.value })}
                    />
                    <small>One per line.</small>
                  </label>
                  <label>
                    Working folder (optional)
                    <input
                      value={draft.cwd}
                      placeholder="C:\Projects\tools"
                      spellCheck={false}
                      disabled={disabled}
                      onChange={(event) => patch({ cwd: event.target.value })}
                    />
                  </label>
                  <fieldset className="mcp-env" disabled={disabled}>
                    <legend>Environment variables</legend>
                    {draft.env.map((item, index) => (
                      <div className="mcp-env-row" key={index}>
                        <input
                          aria-label="Variable name"
                          value={item.key}
                          placeholder="API_KEY"
                          spellCheck={false}
                          readOnly={item.stored}
                          onChange={(event) =>
                            patchEnv(index, { key: event.target.value })
                          }
                        />
                        <input
                          aria-label={`Value for ${item.key || "variable"}`}
                          type="password"
                          autoComplete="new-password"
                          value={item.value}
                          placeholder={
                            item.stored
                              ? "Saved · leave blank to keep"
                              : "Value"
                          }
                          onChange={(event) =>
                            patchEnv(index, { value: event.target.value })
                          }
                        />
                        <button
                          type="button"
                          className="button ghost"
                          aria-label={`Remove ${item.key || "variable"}`}
                          onClick={() =>
                            patch({
                              env: draft.env.filter((_, at) => at !== index),
                            })
                          }
                        >
                          <X size={14} aria-hidden="true" />
                        </button>
                      </div>
                    ))}
                    <button
                      type="button"
                      className="button ghost"
                      onClick={() =>
                        patch({
                          env: [
                            ...draft.env,
                            { key: "", value: "", stored: false },
                          ],
                        })
                      }
                    >
                      Add variable
                    </button>
                    <small>Values are kept in the system vault.</small>
                  </fieldset>
                </>
              ) : (
                <>
                  <label>
                    MCP server URL
                    <input
                      required
                      type="url"
                      pattern={
                        draft.transport === "remote" ? "https://.*" : undefined
                      }
                      value={draft.url}
                      placeholder={
                        draft.transport === "remote"
                          ? "https://example.com/mcp"
                          : "http://127.0.0.1:8931/mcp"
                      }
                      disabled={disabled}
                      onChange={(event) => patch({ url: event.target.value })}
                    />
                  </label>
                  {draft.transport === "remote" && (
                    <label>
                      Authentication
                      <select
                        value={draft.authentication}
                        disabled={disabled}
                        onChange={(event) =>
                          patch({ authentication: event.target.value })
                        }
                      >
                        <option value="oauth">Browser sign-in (OAuth)</option>
                        <option value="none">No authentication</option>
                      </select>
                    </label>
                  )}
                </>
              )}
            </>
          )}
          {editing && (
            <p>
              Changing the command, server URL or authentication clears the old
              connection's saved account and switches it off.
            </p>
          )}
          <div className="mcp-connection-actions">
            <button
              className="button primary"
              type="submit"
              disabled={disabled}
            >
              {busy === "form"
                ? "Saving..."
                : pasting
                  ? "Add servers"
                  : "Save connection"}
            </button>
            <button
              className="button ghost"
              type="button"
              disabled={disabled}
              onClick={() => setAdding(false)}
            >
              Cancel
            </button>
          </div>
        </form>
      )}
      {children(
        (loading || error || matching.length > 0) && (
          <section
            className="mcp-connections mcp-custom-connections"
            aria-labelledby={titleId}
          >
            <header className="mcp-connections-heading">
              <h2 id={titleId}>Custom MCP servers</h2>
              {error && !adding && (
                <button
                  className="button ghost"
                  type="button"
                  disabled={disabled || loading}
                  onClick={() => void run("refresh", async () => {})}
                >
                  Refresh
                </button>
              )}
            </header>
            {loading ? (
              <p role="status">Loading MCP connections…</p>
            ) : matching.length === 0 ? (
              <p>
                {rows.length
                  ? "No MCP connections match your search."
                  : "Add your first MCP to make its tools available to the Agent."}
              </p>
            ) : (
              matching.map((row) => {
                const oauth =
                  row.transport === "remote" && row.authentication === "oauth";
                const ready = !oauth || Boolean(row.account?.connected);
                const result = tests[row.id];
                return (
                  <article
                    className="mcp-connection-row mcp-custom-row"
                    key={row.id}
                  >
                    <div className="mcp-connection-copy">
                      <div className="mcp-custom-heading">
                        <span className="mcp-preset-icon" aria-hidden="true">
                          <TransportIcon transport={row.transport} />
                        </span>
                        <h3>{row.name}</h3>
                      </div>
                      <p className="mcp-connection-url">
                        {row.transport === "stdio" ? (
                          <code>{commandLine(row)}</code>
                        ) : (
                          row.url
                        )}
                      </p>
                      <p>{statusText(row)}</p>
                      {result && (
                        <p
                          className={result.ok ? undefined : "mcp-test-error"}
                          role="status"
                        >
                          {result.text}
                        </p>
                      )}
                    </div>
                    <div className="mcp-connection-actions">
                      {connecting === row.id ? (
                        <button
                          className="button"
                          type="button"
                          disabled={cancelling}
                          onClick={() => void cancel(row)}
                        >
                          {cancelling ? "Cancelling..." : "Cancel sign-in"}
                        </button>
                      ) : ready ? (
                        <>
                          <button
                            className="button ghost"
                            type="button"
                            disabled={disabled}
                            onClick={() => test(row)}
                          >
                            {busy === row.id ? "Working..." : "Test"}
                          </button>
                          {row.account && (
                            <button
                              className="button"
                              type="button"
                              disabled={disabled}
                              onClick={(event) => {
                                if (
                                  row.transport === "stdio" &&
                                  !row.account?.enabled
                                ) {
                                  returnFocus.current = event.currentTarget;
                                  setTrusting(row.id);
                                } else {
                                  setEnabled(row, !row.account?.enabled);
                                }
                              }}
                            >
                              {row.account.enabled ? "Disable" : "Enable"}
                            </button>
                          )}
                        </>
                      ) : (
                        <button
                          className="button primary"
                          type="button"
                          disabled={disabled}
                          onClick={() => connect(row)}
                        >
                          Connect
                        </button>
                      )}
                    </div>
                    {trusting === row.id && (
                      <div className="mcp-connection-confirm">
                        <p>
                          Let Grain run <code>{commandLine(row)}</code> on this
                          PC? It starts only when the Agent uses its tools and
                          stops after a few idle minutes.
                        </p>
                        <div className="mcp-connection-actions">
                          <button
                            ref={confirmButton}
                            type="button"
                            className="button primary"
                            disabled={disabled}
                            onClick={() => setEnabled(row, true)}
                          >
                            Allow and enable
                          </button>
                          <button
                            type="button"
                            className="button ghost"
                            disabled={disabled}
                            onClick={() => setTrusting(null)}
                          >
                            Cancel
                          </button>
                        </div>
                      </div>
                    )}
                    <details className="mcp-preset-settings mcp-custom-settings">
                      <summary>Manage connection</summary>
                      <div className="mcp-connection-actions">
                        {row.account?.connected && (
                          <button
                            className="button ghost"
                            type="button"
                            disabled={disabled}
                            onClick={() => connect(row)}
                          >
                            Sign in again
                          </button>
                        )}
                        {row.account?.connected && (
                          <button
                            className="button ghost"
                            type="button"
                            disabled={disabled}
                            onClick={() =>
                              void run(row.id, () =>
                                commands
                                  .mcpConnectionDisconnect(...owner(row))
                                  .then(unwrapResult),
                              )
                            }
                          >
                            Sign out
                          </button>
                        )}
                        <button
                          className="button ghost"
                          type="button"
                          disabled={disabled}
                          onClick={(event) =>
                            openForm(row, event.currentTarget)
                          }
                        >
                          Edit
                        </button>
                        <button
                          className="button ghost"
                          type="button"
                          disabled={disabled}
                          onClick={(event) => {
                            returnFocus.current = event.currentTarget;
                            setRemoving(row.id);
                          }}
                        >
                          Remove
                        </button>
                      </div>
                      {removing === row.id && (
                        <div className="mcp-connection-confirm">
                          <p>
                            Remove {row.name}? Its tools will be disabled and
                            its saved account or values cleared.
                          </p>
                          <div className="mcp-connection-actions">
                            <button
                              ref={confirmButton}
                              type="button"
                              className="button danger"
                              disabled={disabled}
                              onClick={() =>
                                void run(row.id, async () => {
                                  unwrapResult(
                                    await commands.mcpConnectionRemove(
                                      ...owner(row),
                                    ),
                                  );
                                  if (live.current) setRemoving(null);
                                })
                              }
                            >
                              Remove connection
                            </button>
                            <button
                              type="button"
                              className="button ghost"
                              disabled={disabled}
                              onClick={() => setRemoving(null)}
                            >
                              Keep connection
                            </button>
                          </div>
                        </div>
                      )}
                      {oauth && (
                        <details className="mcp-client-settings">
                          <summary>
                            OAuth app credentials{" "}
                            {row.account?.client_id_configured
                              ? "(configured)"
                              : "(optional)"}
                          </summary>
                          <p>
                            Only needed if this server requires your own OAuth
                            app. Secrets go to the system vault.
                          </p>
                          <p className="mcp-connection-url">
                            Register redirect URI:{" "}
                            <code>
                              http://127.0.0.1:31938/mcp/oauth/callback
                            </code>
                          </p>
                          <form
                            className="mcp-connection-form"
                            onSubmit={(event) => saveClient(event, row)}
                          >
                            <label>
                              Client ID
                              <input
                                name="clientId"
                                required
                                autoComplete="off"
                                disabled={disabled}
                              />
                            </label>
                            <label>
                              Client secret (if required)
                              <input
                                name="clientSecret"
                                type="password"
                                autoComplete="new-password"
                                disabled={disabled}
                              />
                            </label>
                            <div className="mcp-connection-actions">
                              <button
                                className="button"
                                type="submit"
                                disabled={disabled}
                              >
                                Save app credentials
                              </button>
                              {row.account?.client_id_configured && (
                                <button
                                  className="button ghost"
                                  type="button"
                                  disabled={disabled}
                                  onClick={() =>
                                    void run(row.id, () =>
                                      commands
                                        .mcpConnectionClearClientCredentials(
                                          ...owner(row),
                                        )
                                        .then(unwrapResult),
                                    )
                                  }
                                >
                                  Reset app credentials
                                </button>
                              )}
                            </div>
                          </form>
                        </details>
                      )}
                    </details>
                  </article>
                );
              })
            )}
          </section>
        ),
      )}
    </>
  );
}
