import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type McpClient,
  type McpClientStatus,
  type RecallMcpStatus,
} from "@/bindings";
import { Button } from "../components/ui/Button";
import { SettingContainer } from "../components/ui/SettingContainer";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { ToggleSwitch } from "../components/ui/ToggleSwitch";
import { AppMark } from "./AppMark";

type Busy = "switch" | McpClient | null;

/** Recall's "Use your meetings in AI apps" switch and one Connect row per AI
 * app. The MCP server runs only inside an AI app that starts it; this page
 * just edits the gate and the apps' configs, and holds nothing once closed. */
export function RecallMcpSettings() {
  const { t } = useTranslation();
  const [status, setStatus] = useState<RecallMcpStatus | null>(null);
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [open, setOpen] = useState(false);

  const refresh = useCallback(async () => {
    const result = await commands.recallMcpStatus();
    if (result.status === "ok") setStatus(result.data);
    else setError(result.error);
  }, []);

  // Re-check when the window regains focus: the user may have installed an
  // AI app or edited its config in the meantime. Listener lives with the page.
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1600);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const run = async (
    what: Busy,
    action: () => Promise<
      | { status: "ok"; data: RecallMcpStatus }
      | { status: "error"; error: string }
    >,
  ) => {
    setBusy(what);
    setError(null);
    try {
      const result = await action();
      if (result.status === "ok") {
        setStatus(result.data);
      } else {
        setError(result.error);
        await refresh();
      }
    } finally {
      setBusy(null);
    }
  };

  const copySetup = async () => {
    if (!status) return;
    try {
      await navigator.clipboard.writeText(status.setup_json);
      setCopied(true);
    } catch (e) {
      setError(String(e));
    }
  };

  const enabled = status?.enabled ?? false;
  const missingServer = status !== null && status.server_path === null;
  const clients = status?.clients ?? [];
  // Apps on this computer get a row each, connected ones first; the rest fold
  // into one quiet line so the list stays about what you can actually use.
  const present = clients
    .filter((client) => client.state !== "not_installed")
    .sort((a, b) => stateOrder(a.state) - stateOrder(b.state));
  const absent = clients.filter((client) => client.state === "not_installed");
  const connected = present.filter(
    (client) => client.state === "connected" || client.state === "needs_update",
  );
  const needUpdate = present.filter(
    (client) => client.state === "needs_update",
  ).length;
  const showApps = enabled && open;

  return (
    <div className="meet-settings-group">
      <SettingsGroup
        title={t("ui2.meet.settings.mcp.title")}
        info={t("ui2.meet.settings.mcp.info")}
      >
        <ToggleSwitch
          label={t("ui2.meet.settings.mcp.enable")}
          description={t("ui2.meet.settings.mcp.enableDescription")}
          descriptionMode="tooltip"
          grouped
          checked={enabled}
          disabled={status === null}
          isUpdating={busy === "switch"}
          onChange={(value) =>
            void run("switch", () => commands.recallMcpSetEnabled(value))
          }
        />
        {/* The app list folds behind one summary row: you set it up once and
            rarely come back, so it should not fill the page every visit. */}
        {enabled && (
          <button
            type="button"
            className="setting-row meet-mcp-summary"
            aria-expanded={open}
            onClick={() => setOpen((value) => !value)}
          >
            <span className="meet-mcp-summary-marks" aria-hidden="true">
              {(connected.length > 0 ? connected : present).map((client) => (
                <AppMark key={client.client} client={client.client} />
              ))}
            </span>
            <span className="meet-mcp-app-text">
              <span className="meet-mcp-app-name">
                {t("ui2.meet.settings.mcp.apps")}
              </span>
              <span className="meet-mcp-app-state">
                {connected.length > 0
                  ? t("ui2.meet.settings.mcp.connectedList", {
                      apps: connected.map((client) => client.name).join(", "),
                    })
                  : t("ui2.meet.settings.mcp.noneConnected")}
                {needUpdate > 0 && (
                  <span className="meet-mcp-summary-attention">
                    {" · "}
                    {t("ui2.meet.settings.mcp.needUpdate", {
                      count: needUpdate,
                    })}
                  </span>
                )}
              </span>
            </span>
            <span className="meet-mcp-summary-toggle">
              {open
                ? t("ui2.meet.settings.mcp.hide")
                : t("ui2.meet.settings.mcp.manage")}
              <svg
                className={`icon sm meet-mcp-chevron${open ? " is-open" : ""}`}
                aria-hidden="true"
              >
                <use href="#i-chev-right" />
              </svg>
            </span>
          </button>
        )}
        {showApps &&
          present.map((client) => (
            <ClientRow
              key={client.client}
              client={client}
              busy={busy === client.client}
              disabled={busy !== null || missingServer}
              onConnect={() =>
                void run(client.client, () =>
                  commands.recallMcpConnect(client.client),
                )
              }
              onDisconnect={() =>
                void run(client.client, () =>
                  commands.recallMcpDisconnect(client.client),
                )
              }
            />
          ))}
        {showApps && absent.length > 0 && (
          <div className="meet-mcp-missing">
            <span className="meet-mcp-missing-marks" aria-hidden="true">
              {absent.map((client) => (
                <AppMark key={client.client} client={client.client} />
              ))}
            </span>
            <span>
              {t("ui2.meet.settings.mcp.notFound", {
                apps: absent.map((client) => client.name).join(", "),
              })}
            </span>
          </div>
        )}
        {showApps && (
          <SettingContainer
            title={t("ui2.meet.settings.mcp.other")}
            description={t("ui2.meet.settings.mcp.otherDescription")}
            descriptionMode="tooltip"
            grouped
          >
            <Button
              variant="secondary"
              size="sm"
              disabled={missingServer}
              onClick={() => void copySetup()}
            >
              {copied
                ? t("ui2.meet.settings.mcp.copied")
                : t("ui2.meet.settings.mcp.copySetup")}
            </Button>
          </SettingContainer>
        )}
      </SettingsGroup>

      {showApps && !missingServer && (
        <p className="meet-settings-note">
          {t("ui2.meet.settings.mcp.restartNote")}
        </p>
      )}
      {enabled && missingServer && (
        <div className="meet-callout is-error" role="alert">
          <p>{t("ui2.meet.settings.mcp.missingServer")}</p>
        </div>
      )}
      {error && (
        <div className="meet-callout is-error" role="alert">
          <p className="meet-settings-error">{error}</p>
        </div>
      )}
    </div>
  );
}

function ClientRow({
  client,
  busy,
  disabled,
  onConnect,
  onDisconnect,
}: {
  client: McpClientStatus;
  busy: boolean;
  disabled: boolean;
  onConnect: () => void;
  onDisconnect: () => void;
}) {
  const { t } = useTranslation();
  const state = client.state;
  return (
    <div className="setting-row meet-mcp-app">
      <AppMark client={client.client} />
      <div className="meet-mcp-app-text">
        <div className="meet-mcp-app-name">{client.name}</div>
        <div
          className={`meet-mcp-app-state${state === "connected" ? " is-connected" : ""}`}
        >
          {t(`ui2.meet.settings.mcp.state.${state}`)}
        </div>
      </div>
      <div className="meet-mcp-actions">
        {state === "needs_update" && (
          <Button
            variant="primary-soft"
            size="sm"
            disabled={disabled}
            onClick={onConnect}
          >
            {t("ui2.meet.settings.mcp.update")}
          </Button>
        )}
        {(state === "connected" || state === "needs_update") && (
          <Button
            variant="ghost"
            size="sm"
            disabled={disabled}
            onClick={onDisconnect}
          >
            {busy
              ? t("ui2.meet.settings.mcp.working")
              : t("ui2.meet.settings.mcp.disconnect")}
          </Button>
        )}
        {state === "not_connected" && (
          <Button
            variant="secondary"
            size="sm"
            disabled={disabled}
            onClick={onConnect}
          >
            {busy
              ? t("ui2.meet.settings.mcp.working")
              : t("ui2.meet.settings.mcp.connect")}
          </Button>
        )}
      </div>
    </div>
  );
}

function stateOrder(state: McpClientStatus["state"]): number {
  switch (state) {
    case "connected":
      return 0;
    case "needs_update":
      return 1;
    case "not_connected":
      return 2;
    default:
      return 3;
  }
}
