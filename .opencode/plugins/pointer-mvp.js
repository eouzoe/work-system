// Pointer MVP — opencode plugin form of the compiler-style work system.
// History: append-only hash-chained JSONL. Said content snapshotted by CID (blobs/).
// Gates (fail-closed): backlog limit, format deny-unknown, no self-accept,
// host re-verification, order-level human review before closure.
import { createHash } from "node:crypto";
import { appendFileSync, existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";

const H = (s) => createHash("sha256").update(s).digest("hex");
export const BACKLOG_LIMIT = Number(process.env.TRACE_BACKLOG_LIMIT ?? 5);
const MACHINE_PREFIXES = ["You are a subagent", "You are Muse", "You are an expert", "<system", "[SYSTEM", "<available_skills"];
const CHECK_KINDS = new Set(["file_contains", "command_exit0", "file_hash_eq"]);

export function isNoise(text, meta = {}) {
  const t = String(text ?? "").trim();
  if (!t) return "empty";
  if (MACHINE_PREFIXES.some((p) => t.startsWith(p))) return "machine_prefix";
  if (meta.isSubagentFirst && /subagent|唯讀審計|只讀/.test(t.slice(0, 200))) return "subagent_prompt";
  return null;
}

const stableStringify = (v) => Array.isArray(v) ? "[" + v.map(stableStringify).join(",") + "]"
  : v && typeof v === "object" ? "{" + Object.keys(v).sort().map((k) => JSON.stringify(k) + ":" + stableStringify(v[k])).join(",") + "}"
  : JSON.stringify(v);

export class Trace {
  constructor(dir) {
    this.dir = dir; this.histFile = join(dir, "history.jsonl"); this.blobDir = join(dir, "blobs");
    mkdirSync(this.blobDir, { recursive: true });
    this.events = existsSync(this.histFile)
      ? readFileSync(this.histFile, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l))
      : [];
    this.prev = this.events.length ? this.events[this.events.length - 1].hash : "GENESIS";
    const headPath = join(dir, "head.txt");
    if (this.events.length && existsSync(headPath)) {
      const [hseq, hhash] = readFileSync(headPath, "utf8").trim().split(" ");
      const last = this.events[this.events.length - 1];
      if (Number(hseq) !== last.seq || hhash !== last.hash)
        throw new Error("ledger head mismatch: truncation or rewrite detected");
    }
    if (this.events.length && !this.verifyChain())
      throw new Error("hash chain broken on load: refusing to operate on tampered/contaminated history");
  }
  static PROTECTED = new Set(["task_verified", "order_frozen", "order_approved", "order_closed", "said_triaged"]);
  append(kind, fields) {
    if (Trace.PROTECTED.has(kind))
      throw new Error(`protected event ${kind}: public append refused; use the dedicated method`);
    return this.#append(kind, fields);
  }
  #append(kind, fields) {
    const e = { seq: this.events.length, prev: this.prev, kind, ...fields };
    e.hash = H(JSON.stringify(e));
    appendFileSync(this.histFile, JSON.stringify(e) + "\n");
    writeFileSync(join(this.dir, "head.txt"), `${e.seq} ${e.hash}`);
    this.events.push(e); this.prev = e.hash;
    return e;
  }
  verifyChain() {
    let prev = "GENESIS";
    for (let i = 0; i < this.events.length; i++) {
      const e = this.events[i]; const { hash, ...body } = e;
      if (e.seq !== i || e.prev !== prev || H(JSON.stringify(body)) !== hash) return false;
      prev = hash;
    }
    return true;
  }
  sawCid(cid) { return this.events.some((e) => e.cid === cid && e.kind === "said_observed"); }
  backlog() {
    const done = new Set(this.events.filter((e) => e.kind === "said_triaged").map((e) => e.cid));
    return this.events.filter((e) => e.kind === "said_observed" && !done.has(e.cid)).length;
  }
  recordSaid(text, meta = {}) {
    if (meta.source !== "user") return { recorded: false, reason: `source:${meta.source ?? "missing"}` };
    const why = isNoise(text, meta);
    if (why) return { recorded: false, reason: why };
    const cid = H(text.trim());
    if (this.sawCid(cid)) return { recorded: false, reason: "duplicate_cid" };
    writeFileSync(join(this.blobDir, cid + ".txt"), text); // content snapshot at marking time
    const ev = this.#append("said_observed", {
      cid, msg_id: meta.msg_id ?? null, sid8: H(String(meta.msg_id ?? text)).slice(0, 8),
      session: meta.session ?? null, hint: "opencode.db#session_message",
    });
    return { recorded: true, cid, seq: ev.seq };
  }
  triage(cid, disposition = "reviewed", reason = "") {
    return this.#append("said_triaged", { cid, disposition, reason });
  }
  triageOldest(n, disposition = "reviewed", reason = "") {
    const done = new Set(this.events.filter((e) => e.kind === "said_triaged").map((e) => e.cid));
    const pending = this.events.filter((e) => e.kind === "said_observed" && !done.has(e.cid));
    return pending.slice(0, n).map((e) => this.triage(e.cid, disposition, reason).cid);
  }
  readyTasks(orderName) {
    const ev = [...this.events].reverse().find((e) => e.kind === "order_frozen" && e.name === orderName);
    if (!ev?.body) throw new Error(`no frozen order ${orderName}`);
    const verified = new Set(this.events.filter((e) => e.kind === "task_verified").map((e) => e.task));
    return (ev.body.tasks ?? [])
      .filter((t) => !verified.has(t.name) && (t.dependsOn ?? []).every((d) => verified.has(d)))
      .sort((a, b) => (a.priority ?? 2) - (b.priority ?? 2))
      .map((t) => t.name);
  }
  resolve(cid) {
    const p = join(this.blobDir, cid + ".txt");
    if (!existsSync(p)) return null;
    const text = readFileSync(p, "utf8");
    return H(text.trim()) === cid ? text : null;
  }
  createOrder({ name, saidCids, checks, tasks }) {
    if (this.backlog() > BACKLOG_LIMIT) throw new Error(`backlog ${this.backlog()} > ${BACKLOG_LIMIT}: triage said first`);
    for (const c of checks ?? []) {
      if (!CHECK_KINDS.has(c.kind)) throw new Error(`unknown check kind: ${c.kind} (manual is never evidence)`);
      if (!c.path && !c.argv) throw new Error("check needs path or argv");
    }
    // DAG validation: names unique, deps exist, acyclic (Kahn)
    const seen = new Set();
    for (const t of tasks ?? []) {
      if (seen.has(t.name)) throw new Error(`duplicate task name: ${t.name}`);
      seen.add(t.name);
      for (const c of t.checks ?? [])
        if (!CHECK_KINDS.has(c.kind)) throw new Error(`task ${t.name}: unknown check kind ${c.kind}`);
    }
    for (const t of tasks ?? []) for (const d of t.dependsOn ?? [])
      if (!seen.has(d)) throw new Error(`task ${t.name} depends on unknown task ${d}`);
    const indeg = new Map([...seen].map((n) => [n, 0]));
    const adj = new Map([...seen].map((n) => [n, []]));
    for (const t of tasks ?? []) for (const d of t.dependsOn ?? []) { indeg.set(t.name, indeg.get(t.name) + 1); adj.get(d).push(t.name); }
    const q = [...indeg].filter(([, v]) => v === 0).map(([k]) => k);
    let done = 0;
    while (q.length) { const n = q.shift(); done++; for (const m of adj.get(n)) { indeg.set(m, indeg.get(m) - 1); if (!indeg.get(m)) q.push(m); } }
    if (done !== seen.size) throw new Error("task graph has a cycle");
    const order = { name, said: saidCids, checks: checks ?? [], tasks: tasks ?? [] };
    const freeze = H(stableStringify(order));
    this.#append("order_frozen", { name, freeze, said: saidCids, body: order });
    return freeze;
  }
  frozenChecksFor(orderName, taskName) {
    const ev = [...this.events].reverse().find((e) => e.kind === "order_frozen" && e.name === orderName);
    if (!ev?.body) throw new Error(`no frozen order body for ${orderName}: cannot verify against unfrozen checks`);
    const task = (ev.body.tasks ?? []).find((t) => t.name === taskName);
    const checks = task ? (task.checks ?? []) : (ev.body.checks ?? []);
    if (!task && (ev.body.tasks ?? []).length)
      throw new Error(`task ${taskName} not in frozen order ${orderName}: refusing vacuous verification`);
    if (!checks.length)
      throw new Error(`no frozen checks for ${orderName}/${taskName}: refusing vacuous pass`);
    return checks;
  }
  runTaskInSandbox({ name, checks, files, orderName }, exec) {
    // Enforcement: verification ALWAYS uses frozen checks from the ledger.
    // No orderName = no verification path. No caller-supplied checks. No bypass.
    if (!orderName) throw new Error("orderName required: refusing to verify against unfrozen/caller checks");
    checks = this.frozenChecksFor(orderName, name);
    // exec runs inside the sandbox (VM in production). Host re-verifies from frozen checks:
    // file checks against outputs, command checks by actually running argv in a fresh
    // temp dir containing only the outputs (no shell, timeout-bounded).
    const outputs = exec(files);
    const results = [];
    const td = mkdtempSync(join(tmpdir(), "trace-sandbox-"));
    try {
      for (const [p, body] of Object.entries(outputs)) {
        const dest = join(td, p); mkdirSync(join(dest, ".."), { recursive: true }); writeFileSync(dest, body);
      }
      for (const c of checks) {
        let ok = false;
        const body = outputs[c.path];
        if (c.kind === "file_contains") ok = typeof body === "string" && body.includes(c.text);
        else if (c.kind === "file_hash_eq") ok = typeof body === "string" && H(body) === c.hash;
        else if (c.kind === "command_exit0" && c.argv?.length > 0) {
          const r = spawnSync(c.argv[0], c.argv.slice(1), { cwd: td, timeout: 10000, encoding: "utf8" });
          ok = r.status === 0;
        }
        results.push({ kind: c.kind, ok });
      }
    } finally { rmSync(td, { recursive: true, force: true }); }
    const outHash = H(JSON.stringify(outputs));
    const passed = results.every((r) => r.ok);
    // Local sandbox checks are hints only: they can never mint task_verified.
    // Verified status comes exclusively from runViaOikos (host-side VM record).
    this.#append(passed ? "task_checked" : "task_rejected", { task: name, outHash, results });
    return { passed, results, outHash };
  }
  // The ONLY execution path that can produce task_verified for VM tasks:
  // host runs the oikos runner, reads record.json from the host-side state dir,
  // recomputes outputHash, and checks frozen checks against imported outputs.
  // The executor (inside VM) never touches this ledger.
  runViaOikos({ orderName, taskName, runnerBin, stateDir }) {
    const checks = this.frozenChecksFor(orderName, taskName);
    const r = spawnSync(runnerBin, [], {
      env: { ...process.env, OIKOS_STATE_DIR: stateDir, OIKOS_INSTANCE_DIR: join(stateDir, "..", "inst") },
      encoding: "utf8", timeout: 600000,
    });
    if (r.status !== 0) throw new Error(`oikos runner failed (${r.status}): ${(r.stderr || "").slice(0, 300)}`);
    const record = JSON.parse(readFileSync(join(stateDir, "record.json"), "utf8"));
    const imported = join(stateDir, "imported");
    const outputs = {};
    for (const f of ["output.log", "result.txt"]) {
      const p = join(imported, f);
      if (existsSync(p)) outputs[f] = readFileSync(p, "utf8");
    }
    const recomputed = H(readFileSync(join(imported, "output.log")));
    const hashOk = recomputed === record.outputHash && record.status === 0 && record.phase === "done";
    const results = checks.map((c) => {
      const body = outputs[c.path] ?? outputs["output.log"];
      const ok = hashOk && (c.kind === "file_contains" ? typeof body === "string" && body.includes(c.text)
        : c.kind === "file_hash_eq" ? typeof body === "string" && H(body) === c.hash
        : false);
      return { kind: c.kind, ok };
    });
    const passed = hashOk && results.every((x) => x.ok);
    this.#append(passed ? "task_verified" : "task_rejected",
      { task: taskName, order: orderName, run_id: record.run_id, outHash: record.outputHash, via: "oikos-microvm", results });
    return { passed, results, runId: record.run_id, outHash: record.outputHash };
  }
  orderReview({ name, actor, executor }) {
    if (actor === executor) throw new Error("self-accept refused: reviewer must differ from executor");
    const ev = this.#append("order_approved", { order: name, actor });
    return ev.hash;
  }
  closeOrder({ name }) {
    if (this.backlog() > BACKLOG_LIMIT) throw new Error("backlog over limit: cannot close");
    if (!this.events.some((e) => e.kind === "order_approved" && e.order === name))
      throw new Error("order not approved by reviewer: cannot close");
    return this.#append("order_closed", { order: name }).hash;
  }
}

// oikos backend adapter: run a built oikos-run-task runner, return its captured outputs.
// The VM is the sandbox; host re-verification in runTaskInSandbox applies unchanged.
export function oikosExec(runnerBin, env) {
  return () => {
    const r = spawnSync(runnerBin, [], { env: { ...process.env, ...env }, encoding: "utf8", timeout: 600000 });
    if (r.status !== 0) throw new Error(`oikos runner exited ${r.status}: ${(r.stderr || "").slice(0, 200)}`);
    const stateDir = env.OIKOS_STATE_DIR;
    const outputs = {};
    for (const name of ["output.log"]) {
      const p = join(stateDir, "imported", name);
      if (existsSync(p)) outputs[name] = readFileSync(p, "utf8");
    }
    outputs["record.json"] = readFileSync(join(stateDir, "record.json"), "utf8");
    return outputs;
  };
}

// opencode plugin wrapper (hook = lightest intake: record on chat.message for user role)
export const Plugin = async ({ directory }) => {
  const trace = new Trace(join(directory, ".trace", "pointer-mvp"));
  return {
    "chat.message": async (input, output) => {
      if (input?.message?.role !== "user") return;
      const text = (output?.parts ?? []).filter((p) => p.type === "text").map((p) => p.text).join("");
      trace.recordSaid(text, { msg_id: input.message.id, session: input.sessionID, source: "user" });
    },
  };
};
export default Plugin;
