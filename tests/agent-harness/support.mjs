import { mkdir, realpath, writeFile } from "node:fs/promises";
import { resolve, relative, isAbsolute } from "node:path";
import { performance } from "node:perf_hooks";
import { createHash, randomUUID } from "node:crypto";
import assert from "node:assert/strict";

export class Blocked extends Error {}

export async function waitFor(
  description,
  operation,
  { timeoutMs = 20000, intervalMs = 100, signal } = {},
) {
  const started = performance.now();
  let lastError;
  while (performance.now() - started < timeoutMs) {
    signal?.throwIfAborted();
    try {
      const result = await operation();
      if (result) return result;
    } catch (error) {
      lastError = error;
    }
    await new Promise((resolve) => setTimeout(resolve, intervalMs));
  }
  throw new Error(
    `${description} timed out after ${Math.round(performance.now() - started)}ms${lastError ? `: ${lastError.message}` : ""}`,
  );
}

export function scriptedCall(name, args) {
  return {
    tool_calls: [
      {
        id: `harness_${randomUUID()}`,
        type: "function",
        function: { name, arguments: JSON.stringify(args) },
      },
    ],
  };
}

export function scriptedActionName(extensionId, toolId) {
  const id = `${extensionId}:${toolId}`;
  const prefix = id.replace(/[^A-Za-z0-9_-]/g, "_").slice(0, 28);
  const digest = createHash("sha256").update(id).digest("hex").slice(0, 24);
  return `act__${prefix}__${digest}`;
}

export function scriptedAction(body, extensionId, toolId, args, verifySchema, verifyResult) {
  const name = scriptedActionName(extensionId, toolId);
  const calls = body.messages.flatMap((message) => message.tool_calls ?? [])
    .filter((call) => call.function.name === name);
  assert.ok(calls.length <= 1, "Scripted MCP call was replayed");
  if (calls.length) {
    const results = body.messages.filter(
      (message) => message.role === "tool" && message.tool_call_id === calls[0].id,
    );
    assert.equal(results.length, 1, "Expected one result for the exact MCP call");
    return verifyResult(results[0].content);
  }
  const selected = body.tools.find((tool) => tool.function.name === name);
  if (selected) {
    verifySchema(selected.function.parameters);
    return scriptedCall(name, args);
  }
  assert.ok(body.tools.some((tool) => tool.function.name === "search_tools"));
  assert.ok(!body.messages.some((message) => message.role === "tool"),
    "Search did not expose the exact scripted MCP tool");
  return scriptedCall("search_tools", { extension_id: extensionId, queries: [toolId] });
}

export function assertWithin(root, candidate) {
  const rel = relative(resolve(root), resolve(candidate));
  if (!rel || rel.startsWith("..") || isAbsolute(rel))
    throw new Error("Path must be a child of the harness run root");
  return resolve(candidate);
}

export async function writeReport(root, report) {
  const evidence = assertWithin(root, resolve(root, "evidence"));
  await mkdir(evidence, { recursive: true });
  assertWithin(await realpath(root), await realpath(evidence));
  await writeFile(
    resolve(evidence, "report.json"),
    JSON.stringify(report, null, 2),
  );
  const summary = [
    `# Grain Agent acceptance run`,
    "",
    `Run: ${report.runId}`,
    `Evidence: ${report.evidenceClass}`,
    `Commit: ${report.commit}`,
    `Cleanup: ${report.cleanup.status}`,
    "",
    "| Scenario | Result | Detail |",
    "|---|---|---|",
  ];
  for (const result of report.results)
    summary.push(
      `| ${result.id} | ${result.status} | ${(result.error ?? result.description ?? "").replaceAll("|", "\\|").replaceAll("\n", " ")} |`,
    );
  summary.push(
    "",
    "Numbered manual check statuses are unchanged. This run certifies only the paths described in each scenario.",
  );
  await writeFile(resolve(evidence, "report.md"), summary.join("\n") + "\n");
}
