import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { collectSaid, mcpServerConfig, resolveRuntime, setupWorkSystem } from "./index.ts";
import { deriveSaidId } from "./said.ts";

const tempDirs: string[] = [];
function tempDir(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}
afterAll(() => {
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

function userEntry(id: string, text: string, timestamp = "2026-12-17T10:00:00.000Z") {
  return { type: "message", id, timestamp, message: { role: "user", content: text } };
}

interface FakeContextOptions {
  branch?: unknown[];
  entries?: unknown[];
  throwBranch?: boolean;
  throwEntries?: boolean;
  sessionFile?: string;
  throwSessionFile?: boolean;
  sessionId?: string;
  cwd?: string;
}

function fakeContext(options: FakeContextOptions = {}) {
  const calls = { getBranch: 0, getEntries: 0, getSessionFile: 0, notify: [] as unknown[][] };
  const sessionId = options.sessionId ?? "01a28335-f35f-736e-b934-27da33ece4bb";
  const manager: any = {
    getSessionId: () => sessionId,
    getSessionFile: () => {
      calls.getSessionFile++;
      if (options.throwSessionFile) throw new Error("session file unavailable");
      return options.sessionFile;
    }
  };
  if (options.branch !== undefined) {
    manager.getBranch = () => {
      calls.getBranch++;
      if (options.throwBranch) throw new Error("branch unavailable");
      return options.branch;
    };
  }
  if (options.entries !== undefined) {
    manager.getEntries = () => {
      calls.getEntries++;
      if (options.throwEntries) throw new Error("entries unavailable");
      return options.entries;
    };
  }
  const ctx: any = {
    cwd: options.cwd ?? "/tmp",
    ui: { notify: (...args: unknown[]) => calls.notify.push(args) },
    sessionManager: manager
  };
  return { ctx, calls };
}

function fakePi() {
  const servers: Array<{ name: string; config: any }> = [];
  const tools: any[] = [];
  const handlers = new Map<string, (...args: any[]) => any>();
  const pi: any = {
    registerMcpServer: (name: string, config: any) => servers.push({ name, config }),
    registerTool: (tool: any) => tools.push(tool),
    on: (name: string, handler: (...args: any[]) => any) => handlers.set(name, handler)
  };
  return { pi, servers, tools, handlers };
}

const runtime = { command: "/bin/ws", boardDir: "/repo/.work-system-rust", root: "/repo" };

describe("resolveRuntime", () => {
  test("explicit WORK_SYSTEM_BIN wins and keeps bare commands", () => {
    expect(resolveRuntime("/repo", { WORK_SYSTEM_BIN: "work-system-rust", PATH: "" })).toEqual({
      command: "work-system-rust",
      boardDir: "/repo/.work-system-rust",
      root: "/repo"
    });
  });

  test("resolves explicit relative paths against root", () => {
    expect(resolveRuntime("/repo", { WORK_SYSTEM_BIN: "./bin/ws" })?.command).toBe("/repo/bin/ws");
  });

  test("resolves relative WS_ENGINE_DIR and preserves absolute one", () => {
    expect(resolveRuntime("/repo", { WORK_SYSTEM_BIN: "/bin/ws", WS_ENGINE_DIR: "board" })?.boardDir).toBe("/repo/board");
    expect(resolveRuntime("/repo", { WORK_SYSTEM_BIN: "/bin/ws", WS_ENGINE_DIR: "/abs/board" })?.boardDir).toBe("/abs/board");
    expect(resolveRuntime("/repo", { WORK_SYSTEM_BIN: "/bin/ws", WS_ENGINE_DIR: "" })?.boardDir).toBe("/repo/.work-system-rust");
  });

  test("prefers target/debug over target/release", () => {
    const dir = tempDir("ws-pi-runtime-");
    mkdirSync(join(dir, "target/debug"), { recursive: true });
    mkdirSync(join(dir, "target/release"), { recursive: true });
    writeFileSync(join(dir, "target/debug/work-system-rust"), "");
    writeFileSync(join(dir, "target/release/work-system-rust"), "");
    expect(resolveRuntime(dir, {})).toEqual({
      command: join(dir, "target/debug/work-system-rust"),
      boardDir: join(dir, ".work-system-rust"),
      root: dir
    });
  });

  test("falls back to target/release", () => {
    const dir = tempDir("ws-pi-release-");
    mkdirSync(join(dir, "target/release"), { recursive: true });
    writeFileSync(join(dir, "target/release/work-system-rust"), "");
    expect(resolveRuntime(dir, {})?.command).toBe(join(dir, "target/release/work-system-rust"));
  });

  test("falls back to PATH entries and ignores empty segments", () => {
    const dir = tempDir("ws-pi-path-");
    writeFileSync(join(dir, "work-system-rust"), "");
    expect(resolveRuntime("/no-target-here", { PATH: ":" + dir + "::" })?.command).toBe(join(dir, "work-system-rust"));
  });

  test("returns null when no binary can be found", () => {
    expect(resolveRuntime(tempDir("ws-pi-none-"), { PATH: "" })).toBeNull();
  });
});

describe("mcpServerConfig", () => {
  test("produces the pi stdio server config with board binding", () => {
    const config = mcpServerConfig(runtime);
    expect(config).toEqual({
      type: "stdio",
      command: "/bin/ws",
      args: [],
      env: { WS_ENGINE_DIR: "/repo/.work-system-rust" },
      cwd: "/repo",
      exposure: "deferred",
      timeout: 180,
      description: "work-system 板面：工單、階段、意圖、證明與結算（引擎真相由 work-system-rust 持有）"
    });
  });
});

describe("collectSaid", () => {
  test("uses getBranch before getEntries so branched-away messages are excluded", () => {
    const { ctx, calls } = fakeContext({
      branch: [userEntry("on-branch", "分支上的話")],
      entries: [userEntry("on-branch", "分支上的話"), userEntry("stale", "舊分支")],
      sessionFile: "/does/not/exist"
    });
    const said = collectSaid(ctx);
    expect(said.map((record) => record.messageId)).toEqual(["on-branch"]);
    expect(calls.getBranch).toBe(1);
    expect(calls.getEntries).toBe(0);
  });

  test("trusts an empty branch instead of falling back to other entries or the file", () => {
    const dir = tempDir("ws-pi-branch-empty-");
    const file = join(dir, "session.jsonl");
    writeFileSync(file, JSON.stringify(userEntry("file-only", "檔案裡的話")) + "\n");
    const { ctx, calls } = fakeContext({
      branch: [],
      entries: [userEntry("stale", "舊分支")],
      sessionFile: file
    });
    expect(collectSaid(ctx)).toEqual([]);
    expect(calls.getEntries).toBe(0);
    expect(calls.getSessionFile).toBe(0);
  });

  test("falls back to getEntries when getBranch is absent or throws", () => {
    const withoutBranch = fakeContext({ entries: [userEntry("e1", "只有 entries")] });
    expect(collectSaid(withoutBranch.ctx).map((record) => record.messageId)).toEqual(["e1"]);
    const throwingBranch = fakeContext({
      branch: [],
      throwBranch: true,
      entries: [userEntry("e2", "branch 失敗")]
    });
    expect(collectSaid(throwingBranch.ctx).map((record) => record.messageId)).toEqual(["e2"]);
  });

  test("falls back to the session file when both entry sources fail", () => {
    const dir = tempDir("ws-pi-file-fallback-");
    const file = join(dir, "session.jsonl");
    writeFileSync(file, JSON.stringify(userEntry("f1", "檔案原話")) + "\n");
    const { ctx } = fakeContext({
      branch: [],
      throwBranch: true,
      entries: [],
      throwEntries: true,
      sessionFile: file
    });
    expect(collectSaid(ctx).map((record) => record.messageId)).toEqual(["f1"]);
  });

  test("returns an empty list when every source is unavailable", () => {
    const { ctx } = fakeContext({ throwEntries: true, throwSessionFile: true });
    expect(collectSaid(ctx)).toEqual([]);
    const { ctx: unreadable } = fakeContext({ throwEntries: true, sessionFile: "/does/not/exist/session.jsonl" });
    expect(collectSaid(unreadable)).toEqual([]);
  });
});

describe("setupWorkSystem registration", () => {
  test("registers MCP server, tool, context hook, session_start, and session_shutdown", () => {
    const { pi, servers, tools, handlers } = fakePi();
    setupWorkSystem(pi, runtime);
    expect(servers).toHaveLength(1);
    expect(servers[0].name).toBe("work-system");
    expect(servers[0].config.command).toBe("/bin/ws");
    expect(tools.map((tool) => tool.name)).toEqual(["work_said"]);
    expect([...handlers.keys()].sort()).toEqual(["context", "session_shutdown", "session_start"]);
    const parameters = tools[0].parameters;
    expect(parameters.type).toBe("object");
    expect(Object.keys(parameters.properties).sort()).toEqual(["full", "limit"]);
    expect(parameters.additionalProperties).toBe(false);
  });

  test("without runtime skips MCP registration but still registers the tool and hooks", () => {
    const { pi, servers, tools, handlers } = fakePi();
    setupWorkSystem(pi, null);
    expect(servers).toHaveLength(0);
    expect(tools.map((tool) => tool.name)).toEqual(["work_said"]);
    expect([...handlers.keys()].sort()).toEqual(["context", "session_shutdown", "session_start"]);
  });
});

describe("work_said tool", () => {
  function toolFor(piState: ReturnType<typeof fakePi>) {
    return piState.tools[0];
  }

  test("returns the last 20 said by default and truncates long text", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const entries = Array.from({ length: 25 }, (_, index) => userEntry("m" + index, "訊息" + index));
    const long = "x".repeat(200);
    entries.push(userEntry("long", long));
    const { ctx } = fakeContext({ branch: entries });
    const result = await toolFor(state).execute("call-1", {}, undefined, undefined, ctx);
    const payload = JSON.parse(result.content[0].text);
    expect(payload.session).toBe("pi-01a28335");
    expect(payload.said).toHaveLength(20);
    expect(payload.said[0].messageId).toBe("m6");
    expect(payload.said[19].messageId).toBe("long");
    expect(payload.said[19].text).toHaveLength(161);
    expect(payload.said[19].text.endsWith("…")).toBe(true);
    expect(payload.said[19].id).toBe(deriveSaidId("long"));
    expect(result.details).toEqual({ session: "pi-01a28335", count: 20 });
  });

  test("supports full text, limit, and clamps invalid limits", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const long = "y".repeat(200);
    const entries = [
      userEntry("a", "a"),
      userEntry("b", "b"),
      userEntry("c", long)
    ];
    const { ctx } = fakeContext({ branch: entries, sessionId: "abcdef12-0000-0000-0000-000000000000" });

    const full = await toolFor(state).execute("c1", { limit: 2, full: true }, undefined, undefined, ctx);
    const fullPayload = JSON.parse(full.content[0].text);
    expect(fullPayload.session).toBe("pi-abcdef12");
    expect(fullPayload.said.map((item: any) => item.messageId)).toEqual(["b", "c"]);
    expect(fullPayload.said[1].text).toBe(long);

    for (const bad of [0, -5, 0.5]) {
      const clamped = await toolFor(state).execute("c2", { limit: bad }, undefined, undefined, ctx);
      expect(JSON.parse(clamped.content[0].text).said).toHaveLength(1);
    }

    const floored = await toolFor(state).execute("c3", { limit: 2.9 }, undefined, undefined, ctx);
    expect(JSON.parse(floored.content[0].text).said.map((item: any) => item.messageId)).toEqual(["b", "c"]);

    const exact = await toolFor(state).execute("c4", { limit: 50 }, undefined, undefined, ctx);
    expect(JSON.parse(exact.content[0].text).said).toHaveLength(3);
  });

  test("does not truncate text of exactly 160 characters", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const text = "z".repeat(160);
    const { ctx } = fakeContext({ branch: [userEntry("exact", text)] });
    const result = await toolFor(state).execute("call", {}, undefined, undefined, ctx);
    const payload = JSON.parse(result.content[0].text);
    expect(payload.said[0].text).toBe(text);
  });

  test("handles sessions without user messages and undefined params", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const { ctx } = fakeContext({ branch: [] });
    const result = await toolFor(state).execute("call", undefined, undefined, undefined, ctx);
    const payload = JSON.parse(result.content[0].text);
    expect(payload).toEqual({ session: "pi-01a28335", said: [] });
    expect(result.details).toEqual({ session: "pi-01a28335", count: 0 });
  });
});

describe("context hook", () => {
  test("injects the latest said once per user message without mutating the input", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const branch = [userEntry("aa9de184", "本輪原話")];
    const { ctx } = fakeContext({ branch });
    const messages = [{ role: "user", content: "本輪原話" }];
    const event = { type: "context", messages };
    const result = await state.handlers.get("context")!(event, ctx);
    expect(messages).toHaveLength(1);
    expect(result.messages).toHaveLength(2);
    const note = result.messages[1];
    expect(note.role).toBe("custom");
    expect(note.customType).toBe("work-system-said");
    expect(note.display).toBe(false);
    expect(note.content[0].type).toBe("text");
    expect(note.content[0].text).toContain("said=" + deriveSaidId("aa9de184"));
    expect(note.content[0].text).toContain("session=pi-01a28335");
    expect(typeof note.timestamp).toBe("number");

    expect(await state.handlers.get("context")!(event, ctx)).toBeUndefined();

    branch.push(userEntry("b2", "下一輪"));
    const next = await state.handlers.get("context")!(event, ctx);
    expect(next.messages[1].content[0].text).toContain("said=" + deriveSaidId("b2"));
  });

  test("tracks injected said per session and clears on session_shutdown", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, runtime);
    const branch = [userEntry("aa9de184", "原話")];
    const { ctx } = fakeContext({ branch });
    const event = { type: "context", messages: [] };
    expect(await state.handlers.get("context")!(event, ctx)).toBeDefined();
    expect(await state.handlers.get("context")!(event, ctx)).toBeUndefined();

    const other = fakeContext({ branch, sessionId: "ffffffff-0000-0000-0000-000000000000" });
    const otherResult = await state.handlers.get("context")!(event, other.ctx);
    expect(otherResult.messages[0].content[0].text).toContain("session=pi-ffffffff");

    await state.handlers.get("session_shutdown")!();
    expect(await state.handlers.get("context")!(event, ctx)).toBeDefined();
  });

  test("does nothing without a runtime or without said", async () => {
    const noRuntime = fakePi();
    setupWorkSystem(noRuntime.pi, null);
    const { ctx } = fakeContext({ branch: [userEntry("a", "x")] });
    expect(await noRuntime.handlers.get("context")!({ type: "context", messages: [] }, ctx)).toBeUndefined();

    const noSaid = fakePi();
    setupWorkSystem(noSaid.pi, runtime);
    const empty = fakeContext({ branch: [] });
    expect(await noSaid.handlers.get("context")!({ type: "context", messages: [] }, empty.ctx)).toBeUndefined();
  });
});

describe("session_start hook", () => {
  test("warns when a work-system project is missing the binary", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, null);
    const dir = tempDir("ws-pi-start-");
    mkdirSync(join(dir, ".work-system-rust"));
    const { ctx, calls } = fakeContext({ cwd: dir });
    await state.handlers.get("session_start")!({}, ctx);
    expect(calls.notify).toHaveLength(1);
    expect(calls.notify[0][1]).toBe("warning");
    expect(String(calls.notify[0][0])).toContain("work-system-rust");
  });

  test("warns when target/debug/work-system-rust exists but runtime is null", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, null);
    const dir = tempDir("ws-pi-start-bin-");
    mkdirSync(join(dir, "target/debug"), { recursive: true });
    writeFileSync(join(dir, "target/debug/work-system-rust"), "");
    const { ctx, calls } = fakeContext({ cwd: dir });
    await state.handlers.get("session_start")!({}, ctx);
    expect(calls.notify).toHaveLength(1);
  });

  test("stays silent outside work-system projects or when runtime exists", async () => {
    const state = fakePi();
    setupWorkSystem(state.pi, null);
    const plain = tempDir("ws-pi-plain-");
    const { ctx, calls } = fakeContext({ cwd: plain });
    await state.handlers.get("session_start")!({}, ctx);
    expect(calls.notify).toHaveLength(0);

    const withRuntime = fakePi();
    setupWorkSystem(withRuntime.pi, runtime);
    const dir = tempDir("ws-pi-start-runtime-");
    mkdirSync(join(dir, ".work-system-rust"));
    const second = fakeContext({ cwd: dir });
    await withRuntime.handlers.get("session_start")!({}, second.ctx);
    expect(second.calls.notify).toHaveLength(0);
  });
});
