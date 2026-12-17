import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

export interface SaidRecord {
  id: string;
  messageId: string;
  at: string;
  text: string;
}

export interface PiTextBlock {
  type?: string;
  text?: string;
}

export interface PiMessageEntryLike {
  type?: string;
  id?: string;
  timestamp?: string;
  message?: {
    role?: string;
    content?: unknown;
  };
}

const SKIP_PREFIXES = ["<system-update>", "<background-result"];

export function deriveSaidId(messageId: string): string {
  return createHash("sha256").update(messageId, "utf8").digest("hex").slice(0, 8);
}

export function piSessionLabel(sessionId: string): string {
  const head = sessionId.split("-")[0];
  return "pi-" + head;
}

export function userText(content: unknown): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .filter((block) => block && typeof block === "object" && (block as PiTextBlock).type === "text" && typeof (block as PiTextBlock).text === "string")
    .map((block) => (block as PiTextBlock).text as string)
    .join("\n");
}

export function extractSaid(entries: readonly unknown[]): SaidRecord[] {
  const records: SaidRecord[] = [];
  const seen = new Set<string>();
  for (const raw of entries) {
    const entry = raw as PiMessageEntryLike;
    if (!entry || entry.type !== "message") continue;
    if (!entry.message || entry.message.role !== "user") continue;
    const messageId = typeof entry.id === "string" ? entry.id : "";
    if (!messageId) continue;
    const text = userText(entry.message.content).trim();
    if (!text) continue;
    if (SKIP_PREFIXES.some((prefix) => text.startsWith(prefix))) continue;
    const id = deriveSaidId(messageId);
    if (seen.has(id)) continue;
    seen.add(id);
    records.push({
      id,
      messageId,
      at: typeof entry.timestamp === "string" ? entry.timestamp : "",
      text
    });
  }
  return records;
}

export function readSessionEntries(path: string): unknown[] {
  const raw = readFileSync(path, "utf8");
  const entries: unknown[] = [];
  for (const line of raw.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    try {
      const parsed = JSON.parse(trimmed);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) entries.push(parsed);
    } catch {}
  }
  return entries;
}

export function readSaidFile(path: string): SaidRecord[] {
  return extractSaid(readSessionEntries(path));
}
