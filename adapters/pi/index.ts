import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { extractSaid, piSessionLabel, readSaidFile, type SaidRecord } from "./said.ts";

export interface WorkSystemRuntime {
  command: string;
  boardDir: string;
  root: string;
}

const saidParameters = {
  type: "object",
  properties: {
    limit: { type: "number", description: "最多列出幾筆原話（由新到舊取最後 limit 筆，預設 20）" },
    full: { type: "boolean", description: "是否回傳完整原文（預設只截到 160 字）" }
  },
  additionalProperties: false
} as any;

export function resolveRuntime(
  root: string = process.cwd(),
  env: Record<string, string | undefined> = process.env
): WorkSystemRuntime | null {
  const boardDir = env.WS_ENGINE_DIR ? resolve(root, env.WS_ENGINE_DIR) : join(root, ".work-system-rust");
  const explicit = env.WORK_SYSTEM_BIN;
  if (explicit) {
    const command = explicit.includes("/") ? resolve(root, explicit) : explicit;
    return { command, boardDir, root };
  }
  for (const candidate of [join(root, "target/debug/work-system-rust"), join(root, "target/release/work-system-rust")]) {
    if (existsSync(candidate)) return { command: candidate, boardDir, root };
  }
  for (const dir of (env.PATH ?? "").split(":")) {
    if (!dir) continue;
    const candidate = join(dir, "work-system-rust");
    if (existsSync(candidate)) return { command: candidate, boardDir, root };
  }
  return null;
}

export function mcpServerConfig(runtime: WorkSystemRuntime): Record<string, unknown> {
  return {
    type: "stdio",
    command: runtime.command,
    args: [],
    env: { WS_ENGINE_DIR: runtime.boardDir },
    cwd: runtime.root,
    exposure: "deferred",
    timeout: 180,
    description: "work-system 板面：工單、階段、意圖、證明與結算（引擎真相由 work-system-rust 持有）"
  };
}

function truncate(text: string, limit: number): string {
  return text.length <= limit ? text : text.slice(0, limit) + "…";
}

function currentEntries(ctx: ExtensionContext): readonly unknown[] | null {
  const manager = ctx.sessionManager as any;
  if (typeof manager.getBranch === "function") {
    try {
      const branch = manager.getBranch();
      if (Array.isArray(branch)) return branch;
    } catch {}
  }
  try {
    const entries = ctx.sessionManager.getEntries();
    if (Array.isArray(entries)) return entries;
  } catch {}
  return null;
}

export function collectSaid(ctx: ExtensionContext): SaidRecord[] {
  const entries = currentEntries(ctx);
  if (entries !== null) return extractSaid(entries);
  try {
    const file = ctx.sessionManager.getSessionFile();
    if (file) return readSaidFile(file);
  } catch {}
  return [];
}

export function setupWorkSystem(pi: ExtensionAPI, runtime: WorkSystemRuntime | null): void {
  if (runtime) pi.registerMcpServer("work-system", mcpServerConfig(runtime) as any);

  pi.registerTool({
    name: "work_said",
    label: "Work Said",
    description: "列出目前 pi 會話的使用者原話與其 work-system said id（sha256(message id) 前 8 碼）。",
    promptSnippet: "work_said: 列出本會話原話與 work-system said id",
    parameters: saidParameters,
    async execute(_toolCallId: string, params: any, _signal: any, _onUpdate: any, ctx: ExtensionContext) {
      const said = collectSaid(ctx);
      const limit = params && typeof params.limit === "number" ? Math.max(1, Math.floor(params.limit)) : 20;
      const full = Boolean(params && params.full);
      const session = piSessionLabel(ctx.sessionManager.getSessionId());
      const items = said.slice(-limit).map((record) => ({
        id: record.id,
        messageId: record.messageId,
        at: record.at,
        text: full ? record.text : truncate(record.text, 160)
      }));
      return {
        content: [{ type: "text", text: JSON.stringify({ session, said: items }, null, 2) }],
        details: { session, count: items.length }
      };
    }
  } as any);

  const injectedSaid = new Map<string, string>();
  pi.on("context", async (event, ctx) => {
    if (!runtime) return;
    const said = collectSaid(ctx);
    const last = said[said.length - 1];
    if (!last) return;
    const sessionId = ctx.sessionManager.getSessionId();
    if (injectedSaid.get(sessionId) === last.id) return;
    injectedSaid.set(sessionId, last.id);
    const note = {
      role: "custom",
      customType: "work-system-said",
      content: [{ type: "text", text: "work-system: 本輪原話 said=" + last.id + " session=" + piSessionLabel(sessionId) + "（work_plan／work_intent_classify 用此 said）" }],
      display: false,
      timestamp: Date.now()
    };
    return { messages: [...event.messages, note] };
  });

  pi.on("session_shutdown", async () => {
    injectedSaid.clear();
  });

  pi.on("session_start", async (_event, ctx) => {
    if (runtime) return;
    const looksLikeWorkSystem = existsSync(join(ctx.cwd, ".work-system-rust")) || existsSync(join(ctx.cwd, "target/debug/work-system-rust"));
    if (looksLikeWorkSystem) {
      ctx.ui.notify("work-system: 找不到 work-system-rust 執行檔，未註冊 work-system MCP（可用 WORK_SYSTEM_BIN 指定）", "warning");
    }
  });
}

export default function workSystemPiExtension(pi: ExtensionAPI): void {
  setupWorkSystem(pi, resolveRuntime());
}
