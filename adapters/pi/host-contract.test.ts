import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { mcpServerConfig } from "./index.ts";

const repoRoot = resolve(import.meta.dir, "../..");

function findPiRoot(): string | null {
  const candidates: string[] = [];
  if (process.env.PI_CODING_AGENT_ROOT) candidates.push(process.env.PI_CODING_AGENT_ROOT);
  if (process.env.BUN_INSTALL) {
    candidates.push(join(process.env.BUN_INSTALL, "install/global/node_modules/@earendil-works/pi-coding-agent"));
  }
  for (const dir of (process.env.PATH ?? "").split(":")) {
    if (!dir) continue;
    const cli = join(dir, "free-pi-cli");
    if (!existsSync(cli)) continue;
    try {
      let cur = dirname(realpathSync(cli));
      for (let i = 0; i < 8; i++) {
        candidates.push(join(cur, "@earendil-works/pi-coding-agent"));
        candidates.push(join(cur, "node_modules/@earendil-works/pi-coding-agent"));
        const parent = dirname(cur);
        if (parent === cur) break;
        cur = parent;
      }
    } catch {}
  }
  for (const candidate of candidates) {
    try {
      const pkg = JSON.parse(readFileSync(join(candidate, "package.json"), "utf8"));
      if (pkg.name === "@earendil-works/pi-coding-agent") return candidate;
    } catch {}
  }
  return null;
}

const piRoot = findPiRoot();

describe("pi host contract", () => {
  test.skipIf(!piRoot)("project .pi/settings.json resolves ../adapters/pi and loads work_said", async () => {
    const root = piRoot as string;
    const { DefaultResourceLoader } = await import(join(root, "dist/core/resource-loader.js"));
    const { SettingsManager } = await import(join(root, "dist/core/settings-manager.js"));
    const agentDir = mkdtempSync(join(tmpdir(), "ws-pi-host-agent-"));
    try {
      const settings = SettingsManager.create(repoRoot, agentDir, { projectTrusted: true });
      const configured = settings.getProjectSettings().extensions ?? [];
      expect(configured).toContain("../adapters/pi");
      const loader = new DefaultResourceLoader({ cwd: repoRoot, agentDir, settingsManager: settings });
      await loader.reload();
      const result = loader.getExtensions();
      expect(result.errors).toEqual([]);
      const extension = result.extensions.find((entry: any) => entry.path.endsWith("adapters/pi/index.ts"));
      expect(extension).toBeDefined();
      const toolNames = [...(extension.tools?.keys?.() ?? [])];
      expect(toolNames).toContain("work_said");
      expect(extension.handlers instanceof Map).toBe(true);
      expect([...extension.handlers.keys()].sort()).toEqual(["context", "session_shutdown", "session_start"]);
    } finally {
      rmSync(agentDir, { recursive: true, force: true });
    }
  });

  test.skipIf(!piRoot)("free-pi style empty project settings still discovers .pi/extensions symlink", async () => {
    const root = piRoot as string;
    const { DefaultResourceLoader } = await import(join(root, "dist/core/resource-loader.js"));
    const { InMemorySettingsStorage, SettingsManager } = await import(join(root, "dist/core/settings-manager.js"));
    const agentDir = mkdtempSync(join(tmpdir(), "ws-pi-host-autodiscover-"));
    try {
      const settings = SettingsManager.fromStorage(new InMemorySettingsStorage(), { projectTrusted: true });
      expect(settings.getProjectSettings().extensions).toBeUndefined();
      const loader = new DefaultResourceLoader({ cwd: repoRoot, agentDir, settingsManager: settings });
      await loader.reload();
      const result = loader.getExtensions();
      expect(result.errors).toEqual([]);
      const extension = result.extensions.find((entry: any) => entry.path.endsWith("index.ts") && entry.path.includes(".pi/extensions/work-system"));
      expect(extension).toBeDefined();
      expect([...(extension.tools?.keys?.() ?? [])]).toContain("work_said");
    } finally {
      rmSync(agentDir, { recursive: true, force: true });
    }
  });

  test.skipIf(!piRoot)("mcpServerConfig passes pi validateMcpServerConfig", async () => {
    const root = piRoot as string;
    const { validateMcpServerConfig } = await import(join(root, "dist/core/mcp-servers.js"));
    const config = mcpServerConfig({ command: "/bin/ws", boardDir: "/tmp/ws-board", root: repoRoot });
    const validated = validateMcpServerConfig("work-system", config);
    expect(typeof validated).not.toBe("string");
    if (typeof validated === "string") return;
    expect(validated.type).toBe("stdio");
    expect(validated.command).toBe("/bin/ws");
    expect(validated.args).toEqual([]);
    expect(validated.env).toEqual({ WS_ENGINE_DIR: "/tmp/ws-board" });
    expect(validated.cwd).toBe(repoRoot);
    expect(validated.exposure).toBe("deferred");
    expect(validated.timeout).toBe(180);
    expect(typeof validated.description).toBe("string");
  });
});
