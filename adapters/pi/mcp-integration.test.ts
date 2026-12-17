import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { mcpServerConfig } from "./index.ts";

const repoRoot = resolve(import.meta.dir, "../..");

function findBinary(): string | null {
  const candidates = [
    process.env.WORK_SYSTEM_BIN,
    join(repoRoot, "target/debug/work-system-rust"),
    join(repoRoot, "target/release/work-system-rust")
  ].filter((value): value is string => Boolean(value));
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

const binary = findBinary();
const hasVcs = Boolean(Bun.which("jj") || Bun.which("git"));

class McpClient {
  private child: ReturnType<typeof Bun.spawn>;
  private reader: ReadableStreamDefaultReader<Uint8Array>;
  private decoder = new TextDecoder();
  private buffer = "";
  private nextId = 0;

  constructor(config: any, env: Record<string, string> = {}) {
    this.child = Bun.spawn([config.command, ...(config.args ?? [])], {
      cwd: config.cwd,
      env: { ...process.env, ...env, ...(config.env ?? {}) },
      stdin: "pipe",
      stdout: "pipe",
      stderr: "pipe"
    });
    this.reader = (this.child.stdout as ReadableStream<Uint8Array>).getReader();
  }

  private async send(message: unknown): Promise<void> {
    const stream = this.child.stdin as any;
    stream.write(JSON.stringify(message) + "\n");
    await stream.flush();
  }

  private async readMessage(): Promise<any> {
    while (true) {
      const index = this.buffer.indexOf("\n");
      if (index >= 0) {
        const line = this.buffer.slice(0, index);
        this.buffer = this.buffer.slice(index + 1);
        if (!line.trim()) continue;
        try {
          return JSON.parse(line);
        } catch {
          continue;
        }
      }
      const { value, done } = await this.reader.read();
      if (done) throw new Error("MCP server stdout closed");
      this.buffer += this.decoder.decode(value, { stream: true });
    }
  }

  async request(method: string, params: any = {}): Promise<any> {
    const id = ++this.nextId;
    await this.send({ jsonrpc: "2.0", id, method, params });
    while (true) {
      const message = await this.readMessage();
      if (message.id === id) return message;
    }
  }

  async initialize(): Promise<any> {
    const response = await this.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "work-system-pi-adapter-test", version: "0.1.0" }
    });
    await this.send({ jsonrpc: "2.0", method: "notifications/initialized" });
    return response;
  }

  async callTool(name: string, args: any): Promise<any> {
    return this.request("tools/call", { name, arguments: args });
  }

  async close(): Promise<void> {
    try {
      (this.child.stdin as any).end();
    } catch {}
    try {
      await Promise.race([this.child.exited, new Promise((resolvePromise) => setTimeout(resolvePromise, 3000))]);
    } finally {
      try {
        this.child.kill();
      } catch {}
    }
  }
}

function toolText(response: any): string {
  const result = response.result ?? {};
  return (result.content ?? []).filter((item: any) => item.type === "text").map((item: any) => item.text).join("\n");
}

describe("work-system MCP integration through adapter config", () => {
  test.skipIf(!binary)("adapter mcpServerConfig spawns the real server and lists work-system tools", async () => {
    const root = mkdtempSync(join(tmpdir(), "ws-pi-mcp-list-"));
    const client = new McpClient(mcpServerConfig({
      command: binary as string,
      boardDir: join(root, ".work-system-rust"),
      root
    }));
    try {
      const init = await client.initialize();
      expect(init.result?.protocolVersion).toBe("2025-06-18");
      expect(init.result?.serverInfo?.name).toBe("work-system-rust");
      const list = await client.request("tools/list");
      const names = (list.result?.tools ?? []).map((tool: any) => tool.name);
      expect(names.length).toBeGreaterThanOrEqual(25);
      for (const required of [
        "work_status",
        "work_next",
        "work_plan",
        "work_offer",
        "work_take",
        "work_prove",
        "work_done",
        "work_settle",
        "work_init",
        "work_intent_classify",
        "observe"
      ]) {
        expect(names).toContain(required);
      }
      const status = await client.callTool("work_status", { order: "999" });
      expect(Array.isArray(status.result?.content)).toBe(true);
    } finally {
      await client.close();
      rmSync(root, { recursive: true, force: true });
    }
  }, 30000);

  test.skipIf(!binary || !hasVcs)("work_init works on an isolated registry and board", async () => {
    const root = mkdtempSync(join(tmpdir(), "ws-pi-mcp-init-"));
    const projectRoot = join(root, "project");
    mkdirSync(projectRoot, { recursive: true });
    const projectsFile = join(root, "projects.json");
    const boardDir = join(projectRoot, ".work-system-rust");
    const client = new McpClient(mcpServerConfig({
      command: binary as string,
      boardDir,
      root: projectRoot
    }), { WS_PROJECTS_FILE: projectsFile });
    try {
      await client.initialize();
      const init = await client.callTool("work_init", {
        root: projectRoot,
        name: "pi-adapter-itest",
        lines: ["feature"]
      });
      const text = toolText(init);
      expect(text).toContain("initialized");
      expect(text).toContain("project=");
      const configPath = join(projectRoot, ".work-system/config.toml");
      expect(existsSync(configPath)).toBe(true);
      const configText = readFileSync(configPath, "utf8");
      expect(configText).toContain('name = "pi-adapter-itest"');
      expect(configText).toContain('lines = ["feature"]');
      expect(existsSync(boardDir)).toBe(true);
      expect(existsSync(projectsFile)).toBe(true);
      expect(readFileSync(projectsFile, "utf8")).toContain("pi-adapter-itest");
    } finally {
      await client.close();
      rmSync(root, { recursive: true, force: true });
    }
  }, 30000);

  test.skipIf(!binary || !hasVcs)("an isolated initialized board opens with a fresh engine", async () => {
    const root = mkdtempSync(join(tmpdir(), "ws-pi-mcp-board-"));
    const projectRoot = join(root, "project");
    mkdirSync(projectRoot, { recursive: true });
    const projectsFile = join(root, "projects.json");
    const boardDir = join(projectRoot, ".work-system-rust");
    const env = { WS_PROJECTS_FILE: projectsFile };
    const config = mcpServerConfig({
      command: binary as string,
      boardDir,
      root: projectRoot
    });
    let initClient: McpClient | null = new McpClient(config, env);
    let engineClient: McpClient | null = null;
    try {
      await initClient.initialize();
      const init = await initClient.callTool("work_init", {
        root: projectRoot,
        name: "pi-adapter-board-test",
        lines: ["feature"]
      });
      expect(toolText(init)).toContain("initialized");
      await initClient.close();
      initClient = null;

      engineClient = new McpClient(config, env);
      await engineClient.initialize();
      const list = await engineClient.request("tools/list");
      expect((list.result?.tools ?? []).length).toBeGreaterThanOrEqual(25);
      const observed = await engineClient.callTool("observe", {});
      const text = toolText(observed);
      expect(text).toContain("seq=");
      expect(text).toContain("orders=0");
      expect(text).toContain("stages=0");
    } finally {
      if (initClient) await initClient.close();
      if (engineClient) await engineClient.close();
      rmSync(root, { recursive: true, force: true });
    }
  }, 30000);
});
