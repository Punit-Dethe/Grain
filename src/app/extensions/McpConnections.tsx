/* eslint-disable i18next/no-literal-string -- extension UI copy follows the current untranslated Extensions surface. */
import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
  type RefObject,
} from "react";
import {
  Braces,
  Check,
  ChevronRight,
  ListChecks,
  Copy,
  Eye,
  EyeOff,
  Globe,
  Loader2,
  Plus,
  Server,
  Settings2,
  Terminal,
  X,
  Zap,
} from "lucide-react";
import {
  commands,
  type ConnectionView,
  type McpProviderStatus,
} from "@/bindings";
import { Switch } from "@/components/ui/Switch";
import { signInCancelled, unwrapResult } from "./extensionRuntime";
import "./extensions.css";
import "./mcp-connections.css";

type Connection = ConnectionView;
type AccountStatus = Pick<
  McpProviderStatus,
  "connected" | "enabled" | "state" | "client_id_configured"
>;
type Row = Connection & { account?: AccountStatus; statusError?: string };
type Transport = "stdio" | "local-http" | "remote";
/** `stored`: the vault already holds a value; a blank field keeps it. */
type EnvRow = { key: string; value: string; stored: boolean; shown: boolean };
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
type Tone = "on" | "standby" | "off" | "warn" | "error";
type Run = (
  id: string,
  action: () => Promise<unknown>,
  onError?: (message: string) => void,
) => Promise<boolean>;

const TRANSPORTS: {
  value: Transport;
  label: string;
  hint: string;
  Icon: typeof Terminal;
}[] = [
  {
    value: "stdio",
    label: "Command",
    hint: "Grain runs a program on this PC, such as npx or uvx, when the Agent needs it.",
    Icon: Terminal,
  },
  {
    value: "local-http",
    label: "Local URL",
    hint: "A server that is already running on this PC.",
    Icon: Server,
  },
  {
    value: "remote",
    label: "Remote URL",
    hint: "An HTTPS server on the internet. Sign-in happens in your browser.",
    Icon: Globe,
  },
];

const REDIRECT_URI = "http://127.0.0.1:31938/mcp/oauth/callback";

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
/** Error text without the "Error: " prefix that `String(error)` adds. */
const messageOf = (reason: unknown) =>
  reason instanceof Error ? reason.message : String(reason);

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
  env: row.envKeys.map((key) => ({
    key,
    value: "",
    stored: true,
    shown: false,
  })),
});

const argsOf = (draft: Draft) =>
  draft.args.split(/\r?\n/).filter((arg) => arg.trim());
const envKeysOf = (draft: Draft) =>
  draft.env.map((item) => item.key.trim()).filter(Boolean);

/** Grain's definition JSON plus the env values typed in this form. Headers and
 * the OAuth client are kept from the edited row; the form does not change them. */
function definitionOf(draft: Draft, row: Connection | null) {
  const name = draft.name.trim();
  const kept = row?.transport === draft.transport ? row : null;
  const headers =
    kept && Object.keys(kept.headers).length ? { headers: kept.headers } : {};
  if (draft.transport === "stdio") {
    const envKeys = envKeysOf(draft);
    const env = Object.fromEntries(
      draft.env
        .filter((item) => item.key.trim() && item.value)
        .map((item) => [item.key.trim(), item.value]),
    );
    const definition = {
      transport: "stdio",
      name,
      command: draft.command.trim(),
      args: argsOf(draft),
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

/** Mirrors the backend's account-binding check, so the form can say in advance
 * when saving will sign the server out and switch it off. */
function bindingChanges(draft: Draft, row: Connection) {
  if (draft.transport !== row.transport) return true;
  if (draft.transport === "stdio") {
    const keys = envKeysOf(draft);
    return (
      draft.command.trim() !== (row.command ?? "") ||
      argsOf(draft).join("\n") !== row.args.join("\n") ||
      draft.cwd.trim() !== (row.cwd ?? "") ||
      keys.length !== row.envKeys.length ||
      keys.some((key, at) => key !== row.envKeys[at])
    );
  }
  return (
    draft.url.trim() !== row.url ||
    (draft.transport === "remote" &&
      draft.authentication !== row.authentication)
  );
}

type Bundle = { json: string; names: string[] } | { error: string } | null;

/** Reads pasted JSON as people copy it: a client's whole config file, its
 * `mcpServers` (or VS Code `servers`) block, or the bare map of servers. The
 * backend import takes only `{ "mcpServers": {...} }`, so it is rebuilt here. */
function bundleOf(text: string): Bundle {
  if (!text.trim()) return null;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (reason) {
    return { error: `Not valid JSON: ${messageOf(reason)}` };
  }
  const isObject = (item: unknown): item is Record<string, unknown> =>
    typeof item === "object" && item !== null && !Array.isArray(item);
  if (!isObject(value)) return { error: "Expected a JSON object { … }." };
  const key = "mcpServers" in value ? "mcpServers" : "servers";
  let servers = value[key];
  if (servers === undefined) {
    if ("command" in value || "url" in value || "serverUrl" in value)
      return {
        error:
          'Give the server a name: { "mcpServers": { "my-server": { … } } }',
      };
    servers = value;
  }
  if (!isObject(servers) || !Object.keys(servers).length)
    return { error: `"${key}" has no servers in it.` };
  return {
    json: JSON.stringify({ [key]: servers }),
    names: Object.keys(servers),
  };
}

/** Display only: the command as a person would type it. */
const commandLine = (row: Connection) =>
  [row.command ?? "", ...row.args]
    .map((part) => (/\s/.test(part) ? `"${part}"` : part))
    .join(" ");

const TransportIcon = ({
  transport,
  size = 17,
}: {
  transport: string;
  size?: number;
}) => {
  const Icon =
    TRANSPORTS.find((item) => item.value === transport)?.Icon ?? Globe;
  return <Icon size={size} strokeWidth={1.7} aria-hidden="true" />;
};

const needsSignIn = (row: Row) =>
  row.transport === "remote" &&
  row.authentication === "oauth" &&
  !row.account?.connected;

function statusOf(row: Row): { tone: Tone; text: string; detail?: string } {
  if (row.statusError)
    return {
      tone: "error",
      text: "Status unavailable",
      detail: row.statusError,
    };
  const enabled = Boolean(row.account?.enabled);
  if (row.transport === "stdio") {
    if (row.runtime.lastError)
      return {
        tone: "error",
        text: "Couldn't start",
        detail: row.runtime.lastError,
      };
    if (row.runtime.running) return { tone: "on", text: "Running" };
    return enabled
      ? { tone: "standby", text: "Starts when needed" }
      : { tone: "off", text: "Off" };
  }
  if (needsSignIn(row)) return { tone: "warn", text: "Sign in to use" };
  if (!enabled) return { tone: "off", text: "Off" };
  return { tone: "on", text: row.transport === "remote" ? "Connected" : "On" };
}

export function McpConnections({
  query,
  header,
  toolbar,
  actions,
  children,
}: {
  query: string;
  /** Page title block; it shares a row with "Add server" and stays fixed while the page scrolls. */
  header?: ReactNode;
  /** Page-wide actions placed before "Add server". */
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
  /** Open dialog: `null` id adds a server, an id edits that one. */
  const [dialog, setDialog] = useState<{ id: string | null } | null>(null);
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
  const trustButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (trusting) trustButton.current?.focus();
  }, [trusting]);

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
          return { ...row, statusError: messageOf(reason) };
        }
      }),
    );
    if (live.current && serial === request.current) setRows(next);
  }, []);

  useEffect(() => {
    live.current = true;
    void refresh()
      .catch((reason) => live.current && setError(messageOf(reason)))
      .finally(() => live.current && setLoading(false));
    return () => {
      live.current = false;
      request.current++;
      const pending = pendingSignIn.current;
      if (pending) void cancelSignIn(pending).catch(() => {});
    };
  }, [refresh]);

  const run: Run = async (id, action, onError = setError) => {
    if (active.current) return false;
    active.current = true;
    setBusy(id);
    setError(null);
    let ok = true;
    try {
      await action();
    } catch (reason) {
      ok = false;
      if (live.current) onError(messageOf(reason));
    } finally {
      if (live.current) {
        await refresh().catch(
          (reason) =>
            live.current && setError((current) => current ?? messageOf(reason)),
        );
        if (live.current) setBusy(null);
      }
      active.current = false;
    }
    return ok;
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
      if (live.current) setError(messageOf(reason));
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
        result = { ok: true, text: `${count} tool${count === 1 ? "" : "s"}` };
      } catch (reason) {
        result = { ok: false, text: messageOf(reason) };
      }
      if (live.current)
        setTests((current) => ({ ...current, [row.id]: result }));
    });

  const dismissTest = (id: string) => setTests(({ [id]: _, ...rest }) => rest);

  const matching = rows.filter((row) =>
    `${row.name} ${row.url} ${row.command ?? ""}`
      .toLowerCase()
      .includes(query.toLowerCase().trim()),
  );
  const disabled = busy !== null;
  const editing = dialog?.id
    ? (rows.find((row) => row.id === dialog.id) ?? null)
    : null;

  const list = matching.map((row) => {
    const status = statusOf(row);
    const result = tests[row.id];
    const signIn = needsSignIn(row);
    const enabled = Boolean(row.account?.enabled);
    const testing = busy === row.id && !connecting;
    return (
      <div className="mcp-item" key={row.id}>
        <div className="ext-row mcp-row" data-off={!enabled || undefined}>
          <span className="ext-logo">
            <TransportIcon transport={row.transport} />
          </span>
          <div className="ext-row-copy">
            <h3>{row.name}</h3>
            <p className="mcp-meta">
              <span
                className="mcp-status"
                data-tone={result && !result.ok ? "error" : status.tone}
                title={status.detail}
              >
                {result && !result.ok ? "Test failed" : status.text}
              </span>
              {result?.ok && (
                <span className="mcp-tools">
                  <Check size={12} strokeWidth={2.4} aria-hidden="true" />
                  {result.text}
                </span>
              )}
              <span className="mcp-target">
                {row.transport === "stdio" ? commandLine(row) : row.url}
              </span>
            </p>
          </div>
          <div className="mcp-row-actions">
            {!signIn && (
              <button
                className="mcp-action"
                type="button"
                aria-label={`Test ${row.name}`}
                disabled={disabled}
                onClick={() => test(row)}
              >
                {testing ? (
                  <Loader2 size={13} className="mcp-spin" aria-hidden="true" />
                ) : (
                  <Zap size={13} aria-hidden="true" />
                )}
                {testing ? "Testing" : "Test"}
              </button>
            )}
            <button
              className="mcp-action"
              type="button"
              aria-label={`Edit ${row.name}`}
              disabled={disabled}
              onClick={() => setDialog({ id: row.id })}
            >
              <Settings2 size={13} aria-hidden="true" />
              Edit
            </button>
            {connecting === row.id ? (
              <button
                className="button mcp-pill"
                type="button"
                disabled={cancelling}
                onClick={() => void cancel(row)}
              >
                {cancelling ? "Cancelling…" : "Cancel sign-in"}
              </button>
            ) : signIn ? (
              <button
                className="button primary mcp-pill"
                type="button"
                disabled={disabled}
                onClick={() => connect(row)}
              >
                Sign in
              </button>
            ) : (
              row.account && (
                <Switch
                  checked={enabled}
                  disabled={disabled}
                  ariaLabel={`Use ${row.name}`}
                  onChange={(on) => {
                    if (on && row.transport === "stdio") setTrusting(row.id);
                    else setEnabled(row, on);
                  }}
                />
              )
            )}
          </div>
        </div>
        {trusting === row.id && (
          <div className="mcp-note" role="group" aria-label="Allow command">
            <Terminal size={15} aria-hidden="true" />
            <div className="mcp-note-copy">
              <p>Let Grain run this on your PC?</p>
              <code>{commandLine(row)}</code>
              <p className="mcp-note-fine">
                It starts only when the Agent uses its tools, and stops after a
                few idle minutes.
              </p>
            </div>
            <div className="mcp-note-actions">
              <button
                type="button"
                className="button ghost mcp-pill"
                disabled={disabled}
                onClick={() => setTrusting(null)}
              >
                Cancel
              </button>
              <button
                ref={trustButton}
                type="button"
                className="button primary mcp-pill"
                disabled={disabled}
                onClick={() => setEnabled(row, true)}
              >
                Allow and turn on
              </button>
            </div>
          </div>
        )}
        {result && !result.ok && (
          <div className="mcp-note" data-tone="error" role="status">
            <Zap size={15} aria-hidden="true" />
            <pre className="mcp-note-log">{result.text}</pre>
            <button
              type="button"
              className="button ghost mcp-icon-button"
              aria-label="Dismiss test result"
              onClick={() => dismissTest(row.id)}
            >
              <X size={14} aria-hidden="true" />
            </button>
          </div>
        )}
      </div>
    );
  });

  const section = (loading || rows.length > 0 || !query.trim()) && (
    <section className="ext-section mcp-section" aria-labelledby={titleId}>
      <h2 className="ext-label" id={titleId}>
        Your MCP servers
      </h2>
      {loading ? (
        <p className="ext-feedback" role="status">
          Loading your servers…
        </p>
      ) : rows.length === 0 ? (
        <div className="mcp-empty">
          <span className="mcp-empty-marks" aria-hidden="true">
            <Terminal size={15} strokeWidth={1.7} />
            <Server size={15} strokeWidth={1.7} />
            <Globe size={15} strokeWidth={1.7} />
          </span>
          <div className="mcp-empty-copy">
            <h3>Bring your own tools</h3>
            <p>
              Run a command like npx, point at a server on this PC, or paste a
              config from another app.
            </p>
          </div>
          <button
            type="button"
            className="button mcp-pill"
            disabled={disabled}
            onClick={() => setDialog({ id: null })}
          >
            <Plus size={14} aria-hidden="true" />
            Add server
          </button>
        </div>
      ) : matching.length === 0 ? (
        <p className="ext-feedback">No servers match your search.</p>
      ) : (
        <div className="ext-list mcp-list">{list}</div>
      )}
    </section>
  );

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
              disabled={disabled || dialog !== null}
              onClick={() => setDialog({ id: null })}
            >
              <Plus size={15} aria-hidden="true" />
              Add server
            </button>
          </div>
        </div>
        {toolbar}
      </div>
      {error && (
        <p className="extension-inline-error ext-error" role="alert">
          {error}
        </p>
      )}
      {children(section)}
      {dialog && (dialog.id === null || editing) && (
        <ServerDialog
          key={dialog.id ?? "new"}
          row={editing}
          busy={busy}
          run={run}
          fallbackFocus={addButton}
          onClose={() => setDialog(null)}
          onSignIn={(row) => {
            setDialog(null);
            connect(row);
          }}
        />
      )}
    </>
  );
}

/** Add or edit one server. The dialog owns its draft and its own error line;
 * every backend call goes through the page's `run` so only one runs at a time. */
function ServerDialog({
  row,
  busy,
  run,
  fallbackFocus,
  onClose,
  onSignIn,
}: {
  row: Row | null;
  busy: string | null;
  run: Run;
  fallbackFocus: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onSignIn: (row: Row) => void;
}) {
  const id = useId();
  const formId = `${id}-form`;
  const dialogRef = useRef<HTMLElement>(null);
  const [draft, setDraft] = useState<Draft>(() =>
    row ? draftFrom(row) : emptyDraft(),
  );
  const [pasting, setPasting] = useState(false);
  const [config, setConfig] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const [armed, setArmed] = useState(false);
  const [copied, setCopied] = useState(false);
  const disabled = busy !== null;
  const kind = TRANSPORTS.find((item) => item.value === draft.transport)!;
  const oauth = row?.transport === "remote" && row.authentication === "oauth";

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
    const returnTo = document.activeElement as HTMLElement | null;
    dialogRef.current
      ?.querySelector<HTMLElement>("[data-dialog-initial-focus]")
      ?.focus();
    return () => {
      const target = returnTo?.isConnected ? returnTo : fallbackFocus.current;
      target?.focus();
    };
  }, [fallbackFocus]);

  useEffect(() => {
    if (pasting)
      dialogRef.current
        ?.querySelector<HTMLElement>("[data-paste-focus]")
        ?.focus();
  }, [pasting]);

  useEffect(() => {
    if (!armed) return;
    const timer = window.setTimeout(() => setArmed(false), 4000);
    return () => window.clearTimeout(timer);
  }, [armed]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !busy) {
        event.stopPropagation();
        onClose();
      }
      if (event.key !== "Tab") return;
      const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
        "button:not(:disabled), input:not(:disabled), textarea:not(:disabled)",
      );
      if (!focusable?.length) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [busy, onClose]);

  const save = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setError(null);
    void run(
      "form",
      async () => {
        if (pasting) {
          if (!bundle || "error" in bundle)
            throw new Error(bundle?.error ?? "Paste a config first.");
          unwrapResult(await commands.mcpConnectionImportBundle(bundle.json));
        } else {
          const { json, env } = definitionOf(draft, row);
          unwrapResult(
            await (row
              ? commands.mcpConnectionReplace(...owner(row), json, env)
              : commands.mcpConnectionImport(json, env)),
          );
        }
      },
      setError,
    ).then((ok) => ok && onClose());
  };

  const remove = () => {
    if (!row) return;
    if (!armed) return setArmed(true);
    void run(
      row.id,
      () => commands.mcpConnectionRemove(...owner(row)).then(unwrapResult),
      setError,
    ).then((ok) => ok && onClose());
  };

  const saveClient = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!row) return;
    const data = new FormData(event.currentTarget);
    const clientId = String(data.get("clientId") ?? "");
    const clientSecret = String(data.get("clientSecret") ?? "");
    event.currentTarget.reset();
    void run(
      row.id,
      () =>
        commands
          .mcpConnectionSetClientCredentials(
            ...owner(row),
            clientId,
            clientSecret,
          )
          .then(unwrapResult),
      setError,
    );
  };

  const copyRedirect = () =>
    void navigator.clipboard.writeText(REDIRECT_URI).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    });

  const bundle = pasting ? bundleOf(config) : null;
  const resets = row !== null && !pasting && bindingChanges(draft, row);
  const advancedSummary = [
    draft.cwd.trim() && "working folder",
    draft.env.length &&
      `${draft.env.length} variable${draft.env.length === 1 ? "" : "s"}`,
  ]
    .filter(Boolean)
    .join(", ");

  return (
    <div
      className="mcp-dialog-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !busy) onClose();
      }}
    >
      <section
        ref={dialogRef}
        className="mcp-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        aria-describedby={`${id}-description`}
      >
        <header className="mcp-dialog-head">
          <div className="mcp-dialog-heading">
            <h2 id={`${id}-title`}>
              {row ? `Edit ${row.name}` : "Add MCP server"}
            </h2>
            <p id={`${id}-description`}>
              {row
                ? "Change how Grain reaches this server."
                : pasting
                  ? "Paste a config from Claude Desktop, Cursor, VS Code or a server's README."
                  : "Fill in the details, or switch to JSON to paste a config."}
            </p>
          </div>
          <button
            className="mcp-dialog-close"
            type="button"
            aria-label="Close"
            disabled={disabled}
            onClick={onClose}
          >
            <X size={16} aria-hidden="true" />
          </button>
          {!row && (
            <div
              className="segmented mcp-segmented mcp-mode"
              role="group"
              aria-label="How to add"
            >
              {[
                [false, "Form"],
                [true, "JSON"],
              ].map(([json, label]) => (
                <button
                  key={String(label)}
                  type="button"
                  className={pasting === json ? "active" : ""}
                  aria-pressed={pasting === json}
                  disabled={disabled}
                  onClick={() => {
                    setPasting(Boolean(json));
                    setError(null);
                  }}
                >
                  {json ? (
                    <Braces size={14} aria-hidden="true" />
                  ) : (
                    <ListChecks size={14} aria-hidden="true" />
                  )}
                  {label}
                </button>
              ))}
            </div>
          )}
        </header>

        <div className="mcp-dialog-body">
          <form id={formId} className="mcp-form" onSubmit={save}>
            {pasting ? (
              <label className="mcp-field">
                <span className="mcp-field-label">
                  Config
                  <span className="mcp-field-aside">
                    Values under "env" go to the system vault
                  </span>
                </span>
                <textarea
                  data-paste-focus
                  className="mcp-input mcp-code mcp-json"
                  required
                  rows={12}
                  maxLength={65536}
                  spellCheck={false}
                  placeholder={CONFIG_EXAMPLE}
                  value={config}
                  disabled={disabled}
                  onChange={(event) => setConfig(event.target.value)}
                />
                <span
                  className="mcp-json-check"
                  data-tone={
                    !bundle ? undefined : "error" in bundle ? "error" : "on"
                  }
                  role="status"
                >
                  {!bundle ? (
                    'Paste the whole file, the "mcpServers" block, or just the servers inside it.'
                  ) : "error" in bundle ? (
                    bundle.error
                  ) : (
                    <>
                      <Check size={13} strokeWidth={2.4} aria-hidden="true" />
                      {bundle.names.length === 1
                        ? `1 server: ${bundle.names[0]}`
                        : `${bundle.names.length} servers: ${bundle.names.join(", ")}`}
                    </>
                  )}
                </span>
              </label>
            ) : (
              <>
                <div className="mcp-field">
                  <span className="mcp-field-label" id={`${id}-type`}>
                    Type
                  </span>
                  <div
                    className="segmented mcp-segmented"
                    role="group"
                    aria-labelledby={`${id}-type`}
                  >
                    {TRANSPORTS.map(({ value, label, Icon }) => (
                      <button
                        key={value}
                        type="button"
                        className={draft.transport === value ? "active" : ""}
                        aria-pressed={draft.transport === value}
                        disabled={disabled}
                        onClick={() => patch({ transport: value })}
                      >
                        <Icon size={14} strokeWidth={1.8} aria-hidden="true" />
                        {label}
                      </button>
                    ))}
                  </div>
                  <span className="mcp-hint">{kind.hint}</span>
                </div>

                <label className="mcp-field">
                  <span className="mcp-field-label">Name</span>
                  <input
                    data-dialog-initial-focus
                    className="mcp-input"
                    required
                    value={draft.name}
                    placeholder="Team tools"
                    maxLength={120}
                    disabled={disabled}
                    onChange={(event) => patch({ name: event.target.value })}
                  />
                </label>

                {draft.transport === "stdio" ? (
                  <>
                    <label className="mcp-field">
                      <span className="mcp-field-label">Command</span>
                      <input
                        className="mcp-input mcp-code"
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
                    <label className="mcp-field">
                      <span className="mcp-field-label">
                        Arguments
                        <span className="mcp-field-aside">One per line</span>
                      </span>
                      <textarea
                        className="mcp-input mcp-code"
                        rows={3}
                        value={draft.args}
                        placeholder={"-y\n@modelcontextprotocol/server-memory"}
                        spellCheck={false}
                        disabled={disabled}
                        onChange={(event) =>
                          patch({ args: event.target.value })
                        }
                      />
                    </label>

                    <div
                      className="mcp-disclosure"
                      data-open={advanced || undefined}
                    >
                      <button
                        type="button"
                        className="mcp-disclosure-toggle"
                        aria-expanded={advanced}
                        aria-controls={`${id}-advanced`}
                        onClick={() => setAdvanced(!advanced)}
                      >
                        <ChevronRight size={14} aria-hidden="true" />
                        Folder and environment
                        {advancedSummary && (
                          <span className="mcp-disclosure-meta">
                            {advancedSummary}
                          </span>
                        )}
                      </button>
                      {advanced && (
                        <div
                          className="mcp-disclosure-body"
                          id={`${id}-advanced`}
                        >
                          <label className="mcp-field">
                            <span className="mcp-field-label">
                              Working folder
                              <span className="mcp-field-aside">Optional</span>
                            </span>
                            <input
                              className="mcp-input mcp-code"
                              value={draft.cwd}
                              placeholder="C:\Projects\tools"
                              spellCheck={false}
                              disabled={disabled}
                              onChange={(event) =>
                                patch({ cwd: event.target.value })
                              }
                            />
                          </label>
                          <fieldset
                            className="mcp-field mcp-env"
                            disabled={disabled}
                          >
                            <legend className="mcp-field-label">
                              Environment variables
                              <span className="mcp-field-aside">
                                Kept in the system vault
                              </span>
                            </legend>
                            {draft.env.map((item, index) => (
                              <div className="mcp-env-row" key={index}>
                                <input
                                  className="mcp-input mcp-code"
                                  aria-label="Variable name"
                                  value={item.key}
                                  placeholder="API_KEY"
                                  spellCheck={false}
                                  readOnly={item.stored}
                                  onChange={(event) =>
                                    patchEnv(index, { key: event.target.value })
                                  }
                                />
                                <span className="mcp-secret">
                                  <input
                                    className="mcp-input mcp-code"
                                    aria-label={`Value for ${item.key || "variable"}`}
                                    type={item.shown ? "text" : "password"}
                                    autoComplete="new-password"
                                    spellCheck={false}
                                    value={item.value}
                                    placeholder={
                                      item.stored
                                        ? "Saved · blank keeps it"
                                        : "Value"
                                    }
                                    onChange={(event) =>
                                      patchEnv(index, {
                                        value: event.target.value,
                                      })
                                    }
                                  />
                                  <button
                                    type="button"
                                    className="mcp-secret-toggle"
                                    aria-label={
                                      item.shown ? "Hide value" : "Show value"
                                    }
                                    aria-pressed={item.shown}
                                    onClick={() =>
                                      patchEnv(index, { shown: !item.shown })
                                    }
                                  >
                                    {item.shown ? (
                                      <EyeOff size={14} aria-hidden="true" />
                                    ) : (
                                      <Eye size={14} aria-hidden="true" />
                                    )}
                                  </button>
                                </span>
                                <button
                                  type="button"
                                  className="button ghost mcp-icon-button"
                                  aria-label={`Remove ${item.key || "variable"}`}
                                  onClick={() =>
                                    patch({
                                      env: draft.env.filter(
                                        (_, at) => at !== index,
                                      ),
                                    })
                                  }
                                >
                                  <X size={14} aria-hidden="true" />
                                </button>
                              </div>
                            ))}
                            <button
                              type="button"
                              className="mcp-link mcp-add-variable"
                              onClick={() =>
                                patch({
                                  env: [
                                    ...draft.env,
                                    {
                                      key: "",
                                      value: "",
                                      stored: false,
                                      shown: true,
                                    },
                                  ],
                                })
                              }
                            >
                              <Plus size={13} aria-hidden="true" />
                              Add variable
                            </button>
                          </fieldset>
                        </div>
                      )}
                    </div>
                  </>
                ) : (
                  <>
                    <label className="mcp-field">
                      <span className="mcp-field-label">Server URL</span>
                      <input
                        className="mcp-input mcp-code"
                        required
                        type="url"
                        pattern={
                          draft.transport === "remote"
                            ? "https://.*"
                            : undefined
                        }
                        value={draft.url}
                        placeholder={
                          draft.transport === "remote"
                            ? "https://example.com/mcp"
                            : "http://127.0.0.1:8931/mcp"
                        }
                        spellCheck={false}
                        disabled={disabled}
                        onChange={(event) => patch({ url: event.target.value })}
                      />
                    </label>
                    {draft.transport === "remote" && (
                      <div className="mcp-field">
                        <span className="mcp-field-label" id={`${id}-auth`}>
                          Account
                        </span>
                        <div
                          className="segmented mcp-segmented"
                          role="group"
                          aria-labelledby={`${id}-auth`}
                        >
                          {[
                            ["oauth", "Sign in with browser"],
                            ["none", "No account needed"],
                          ].map(([value, label]) => (
                            <button
                              key={value}
                              type="button"
                              className={
                                draft.authentication === value ? "active" : ""
                              }
                              aria-pressed={draft.authentication === value}
                              disabled={disabled}
                              onClick={() => patch({ authentication: value })}
                            >
                              {label}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}
                  </>
                )}
              </>
            )}
          </form>

          {oauth && row && (
            <div className="mcp-dialog-section">
              <div className="mcp-account">
                <div>
                  <h3>
                    {row.account?.connected ? "Signed in" : "Not signed in"}
                  </h3>
                  <p>
                    {row.account?.connected
                      ? "Grain uses this account when the Agent calls the server."
                      : "Sign in so the Agent can use this server."}
                  </p>
                </div>
                <div className="mcp-account-actions">
                  {row.account?.connected && (
                    <button
                      type="button"
                      className="button ghost mcp-pill"
                      disabled={disabled}
                      onClick={() =>
                        void run(
                          row.id,
                          () =>
                            commands
                              .mcpConnectionDisconnect(...owner(row))
                              .then(unwrapResult),
                          setError,
                        )
                      }
                    >
                      Sign out
                    </button>
                  )}
                  <button
                    type="button"
                    className="button mcp-pill"
                    disabled={disabled}
                    onClick={() => onSignIn(row)}
                  >
                    {row.account?.connected ? "Sign in again" : "Sign in"}
                  </button>
                </div>
              </div>
              <details className="mcp-disclosure mcp-oauth-app">
                <summary className="mcp-disclosure-toggle">
                  <ChevronRight size={14} aria-hidden="true" />
                  Use your own OAuth app
                  <span className="mcp-disclosure-meta">
                    {row.account?.client_id_configured ? "Set up" : "Optional"}
                  </span>
                </summary>
                <form className="mcp-disclosure-body" onSubmit={saveClient}>
                  <p className="mcp-hint">
                    Only if the server asks for your own app. Register this
                    redirect address with it:
                  </p>
                  <div className="mcp-chip">
                    <code>{REDIRECT_URI}</code>
                    <button
                      type="button"
                      className="mcp-secret-toggle"
                      aria-label={copied ? "Copied" : "Copy redirect address"}
                      onClick={copyRedirect}
                    >
                      {copied ? (
                        <Check size={14} aria-hidden="true" />
                      ) : (
                        <Copy size={14} aria-hidden="true" />
                      )}
                    </button>
                  </div>
                  <div className="mcp-pair">
                    <label className="mcp-field">
                      <span className="mcp-field-label">Client ID</span>
                      <input
                        className="mcp-input mcp-code"
                        name="clientId"
                        required
                        autoComplete="off"
                        spellCheck={false}
                        disabled={disabled}
                      />
                    </label>
                    <label className="mcp-field">
                      <span className="mcp-field-label">
                        Client secret
                        <span className="mcp-field-aside">If required</span>
                      </span>
                      <input
                        className="mcp-input mcp-code"
                        name="clientSecret"
                        type="password"
                        autoComplete="new-password"
                        disabled={disabled}
                      />
                    </label>
                  </div>
                  <div className="mcp-inline-actions">
                    {row.account?.client_id_configured && (
                      <button
                        type="button"
                        className="button ghost mcp-pill"
                        disabled={disabled}
                        onClick={() =>
                          void run(
                            row.id,
                            () =>
                              commands
                                .mcpConnectionClearClientCredentials(
                                  ...owner(row),
                                )
                                .then(unwrapResult),
                            setError,
                          )
                        }
                      >
                        Reset
                      </button>
                    )}
                    <button
                      type="submit"
                      className="button mcp-pill"
                      disabled={disabled}
                    >
                      Save app
                    </button>
                  </div>
                </form>
              </details>
            </div>
          )}
        </div>

        {(error || resets) && (
          <div className="mcp-dialog-notice">
            {error ? (
              <p className="mcp-alert" role="alert">
                {error}
              </p>
            ) : (
              <p className="mcp-hint">
                Saving this change signs the server out and switches it off
                until you turn it back on.
              </p>
            )}
          </div>
        )}

        <footer className="mcp-dialog-foot">
          {row && (
            <button
              type="button"
              className="button ghost mcp-pill mcp-remove"
              data-armed={armed || undefined}
              disabled={disabled}
              onBlur={() => setArmed(false)}
              onClick={remove}
            >
              {armed ? "Click again to remove" : "Remove server"}
            </button>
          )}
          <span className="mcp-dialog-spacer" />
          <button
            type="button"
            className="button ghost mcp-pill"
            disabled={disabled}
            onClick={onClose}
          >
            Cancel
          </button>
          <button
            type="submit"
            form={formId}
            className="button primary mcp-pill"
            disabled={disabled}
          >
            {busy === "form" ? (
              <>
                <Loader2 size={14} className="mcp-spin" aria-hidden="true" />
                Saving
              </>
            ) : pasting ? (
              bundle && "names" in bundle && bundle.names.length > 1 ? (
                `Add ${bundle.names.length} servers`
              ) : (
                "Add server"
              )
            ) : row ? (
              "Save changes"
            ) : (
              "Add server"
            )}
          </button>
        </footer>
      </section>
    </div>
  );
}
