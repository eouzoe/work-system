import { describe, expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { deriveSaidId, extractSaid, piSessionLabel, readSaidFile, readSessionEntries, userText } from "./said.ts";

describe("deriveSaidId", () => {
  test("matches known sha256 prefixes", () => {
    expect(deriveSaidId("aa9de184")).toBe("0319c13c");
    expect(deriveSaidId("hello")).toBe("2cf24dba");
  });

  test("hashes UTF-8 message ids", () => {
    expect(deriveSaidId("原話")).toBe("52fe08ab");
  });

  test("is stable and eight lowercase hex characters for arbitrary ids", () => {
    const a = deriveSaidId("abc");
    const b = deriveSaidId("abc");
    expect(a).toBe(b);
    expect(a).toMatch(/^[0-9a-f]{8}$/);
  });
});

describe("piSessionLabel", () => {
  test("uses the first uuid segment", () => {
    expect(piSessionLabel("01a28335-f35f-736e-b934-27da33ece4bb")).toBe("pi-01a28335");
  });

  test("handles ids without dashes", () => {
    expect(piSessionLabel("deadbeef")).toBe("pi-deadbeef");
  });
});

describe("userText", () => {
  test("passes through strings", () => {
    expect(userText("hi")).toBe("hi");
    expect(userText("")).toBe("");
  });

  test("joins text blocks and ignores non-text blocks", () => {
    expect(userText([
      { type: "text", text: "a" },
      { type: "image", data: "..." },
      { type: "text", text: "b" },
      { type: "text", text: 42 }
    ])).toBe("a\nb");
  });

  test("returns empty string for unsupported content", () => {
    expect(userText(undefined)).toBe("");
    expect(userText(null)).toBe("");
    expect(userText(42)).toBe("");
    expect(userText([])).toBe("");
    expect(userText([{ type: "image" }])).toBe("");
  });
});

describe("extractSaid", () => {
  test("keeps user messages in order with stable ids", () => {
    const entries = [
      { type: "session", id: "header" },
      { type: "message", id: "aa9de184", timestamp: "2026-12-17T10:03:01.578Z", message: { role: "user", content: "第一則" } },
      { type: "message", id: "b1", timestamp: "2026-12-17T10:04:00.000Z", message: { role: "assistant", content: "回覆" } },
      { type: "message", id: "b2", timestamp: "2026-12-17T10:05:00.000Z", message: { role: "user", content: [{ type: "text", text: "第二則" }] } }
    ];
    const said = extractSaid(entries);
    expect(said.map((record) => record.messageId)).toEqual(["aa9de184", "b2"]);
    expect(said[0]).toEqual({ id: "0319c13c", messageId: "aa9de184", at: "2026-12-17T10:03:01.578Z", text: "第一則" });
    expect(said[1].text).toBe("第二則");
  });

  test("skips headers, non-user messages, empty text, missing ids, and synthetic prefixes", () => {
    const entries = [
      { type: "message", id: "u1", message: { role: "user", content: "   " } },
      { type: "message", message: { role: "user", content: "沒有 id" } },
      { type: "message", id: 123, message: { role: "user", content: "非字串 id" } },
      { type: "message", id: "u2", message: { role: "assistant", content: "助手" } },
      { type: "message", id: "u3", message: { role: "toolResult", content: "工具" } },
      { type: "message", id: "u4", message: { role: "user", content: "<system-update>內部" } },
      { type: "message", id: "u5", message: { role: "user", content: "<background-result>完成" } },
      { type: "message", id: "u6", message: { role: "user", content: [{ type: "image" }] } },
      { type: "custom", id: "u7", message: { role: "user", content: "自訂條目" } }
    ];
    expect(extractSaid(entries)).toEqual([]);
  });

  test("dedupes repeated message ids and keeps the first record", () => {
    const entries = [
      { type: "message", id: "aa9de184", timestamp: "t1", message: { role: "user", content: "第一次" } },
      { type: "message", id: "aa9de184", timestamp: "t2", message: { role: "user", content: "重複" } }
    ];
    const said = extractSaid(entries);
    expect(said).toHaveLength(1);
    expect(said[0].text).toBe("第一次");
    expect(said[0].at).toBe("t1");
  });

  test("trims text, supports unicode, and defaults missing timestamps", () => {
    const entries = [
      { type: "message", id: "x1", message: { role: "user", content: "  前後空白\n第二行  " } },
      { type: "message", id: "x2", timestamp: 999, message: { role: "user", content: [{ type: "text", text: "😀 原話" }] } }
    ];
    const said = extractSaid(entries);
    expect(said[0].text).toBe("前後空白\n第二行");
    expect(said[0].at).toBe("");
    expect(said[1].text).toBe("😀 原話");
    expect(said[1].at).toBe("");
  });

  test("returns an empty list for empty or malformed input", () => {
    expect(extractSaid([])).toEqual([]);
    expect(extractSaid([null, undefined, 1, "x", {}])).toEqual([]);
  });
});

describe("readSessionEntries / readSaidFile", () => {
  test("skips blank lines, invalid json, and non-object lines", () => {
    const dir = mkdtempSync(join(tmpdir(), "ws-pi-said-"));
    const file = join(dir, "session.jsonl");
    writeFileSync(file, [
      "",
      "not json",
      "123",
      "\"string\"",
      "[]",
      JSON.stringify({ type: "session", id: "s1" }),
      JSON.stringify({ type: "message", id: "aa9de184", message: { role: "user", content: "原話" } })
    ].join("\n") + "\n");
    const entries = readSessionEntries(file);
    expect(entries).toHaveLength(2);
    const said = readSaidFile(file);
    expect(said).toHaveLength(1);
    expect(said[0].id).toBe("0319c13c");
    expect(said[0].text).toBe("原話");
  });

  test("supports empty files", () => {
    const dir = mkdtempSync(join(tmpdir(), "ws-pi-said-empty-"));
    const file = join(dir, "empty.jsonl");
    writeFileSync(file, "");
    expect(readSessionEntries(file)).toEqual([]);
    expect(readSaidFile(file)).toEqual([]);
  });
});
