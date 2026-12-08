import { useCallback, useEffect, useRef, useState } from "react";
import { commands, type McpProviderStatus } from "@/bindings";
import { Switch } from "@/components/ui/Switch";
import { filterExtensions, unwrapResult } from "./extensionRuntime";
import exaIcon from "./icons/exa.png";
import "./extensions.css";

// Render inline so WebKit never fetches this SVG as a JavaScript module in dev.
function RecallIcon() {
  return (
    <svg viewBox="0 0 24 24" width={22} height={22} aria-hidden="true">
      <rect width={24} height={24} rx={5.5} fill="#111" />
      <path
        d="M6 10.5v3M9 8v8M12 6.5v11M15 8.5v7M18 10.5v3"
        stroke="#fff"
        strokeWidth={1.6}
        strokeLinecap="round"
      />
    </svg>
  );
}

/** Extensions that ship with Grain. They need no account, so a switch is the whole control. */
export function BuiltInExtensions({ query }: { query: string }) {
  const [rows, setRows] = useState<McpProviderStatus[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(false);

  const refresh = useCallback(async () => {
    const status = unwrapResult(await commands.mcpProviderStatus(true));
    status.sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
    );
    if (mounted.current) setRows(status);
  }, []);

  useEffect(() => {
    mounted.current = true;
    void refresh().catch(
      (reason) => mounted.current && setError(String(reason)),
    );
    return () => {
      mounted.current = false;
    };
  }, [refresh]);

  const toggle = async (row: McpProviderStatus, on: boolean) => {
    if (busy) return;
    setBusy(row.id);
    setError(null);
    try {
      // First switch-on connects (and may prepare what it runs); after that
      // the switch only turns the Agent's use of it on and off.
      if (on && !row.connected)
        unwrapResult(await commands.mcpConnectProvider(row.id));
      else unwrapResult(await commands.mcpSetProviderEnabled(row.id, on));
      await refresh();
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    } finally {
      if (mounted.current) setBusy(null);
    }
  };

  const visible = filterExtensions(rows ?? [], query);

  // Rows only: the page puts them first in the one Connected list.
  return (
    <>
      {error && (
        <p className="ext-row ext-row-error" role="alert">
          {error}
        </p>
      )}
      {visible.map((row) => (
        <div key={row.id} className="ext-row">
          <span className="ext-logo">
            {row.id === "exa" && (
              <img src={exaIcon} alt="" width={22} height={22} />
            )}
            {row.id === "recall" && <RecallIcon />}
          </span>
          <div className="ext-row-copy">
            <h3>{row.name}</h3>
            <p>{row.description}</p>
          </div>
          <Switch
            checked={row.enabled}
            disabled={busy !== null}
            ariaLabel={`Use ${row.name}`}
            onChange={(on) => void toggle(row, on)}
          />
        </div>
      ))}
    </>
  );
}
