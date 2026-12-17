import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const quintBin = process.env.QUINT_BIN || "quint";
const outDir = join(root, "tests", "fixtures", "itf");
mkdirSync(outDir, { recursive: true });
for (const entry of readdirSync(outDir)) {
  if (entry.endsWith(".itf.json")) rmSync(join(outDir, entry), { force: true });
}

const version = execFileSync(quintBin, ["--version"], { encoding: "utf8" }).trim();

function tagsFor(specName, states) {
  const tags = new Set();
  const payload = (s) => s.payloads || [];
  if (specName === "eventchain") {
    for (const s of states) {
      if (s.verifyOk) tags.add("verify-ok");
      if (s.tampered) tags.add(`tamper-${s.tamperKind}`);
      if (s.migrated) tags.add("migrated");
      if (s.curEpoch && s.curEpoch["#bigint"] && s.curEpoch["#bigint"] !== "0") tags.add("rotated");
      if (s.checkpointSeq && s.checkpointSeq["#bigint"] && s.checkpointSeq["#bigint"] !== "0") tags.add("checkpointed");
    }
    if (states.some((s) => payload(s).length >= 3)) tags.add("full");
  } else {
    for (const s of states) {
      const kinds = (s.history || []).map((h) => h.t);
      if (s.stageState === "handed_in") tags.add("handed-in");
      if (s.stageState === "accepted") tags.add("accepted");
      if (s.stageState === "archived") tags.add("archived");
      if (s.stageState === "rejected") tags.add("rejected");
      if (kinds.includes("ProofFailed")) tags.add("proof-failed");
      if (kinds.includes("ProofTimedOut")) tags.add("proof-timeout");
      if (kinds.includes("ProofPassed")) tags.add("proof-passed");
    }
  }
  return tags;
}

const specs = [
  { name: "eventchain", path: "formal/eventchain.qnt", maxSteps: 24 },
  { name: "stepflow", path: "formal/stepflow.qnt", maxSteps: 16 },
];
const seedPool = Array.from({ length: 40 }, (_, i) => i + 1);
const traces = [];

for (const spec of specs) {
  const candidates = [];
  for (const seed of seedPool) {
    const tmpPath = join(outDir, `.tmp-${spec.name}-${seed}.json`);
    try {
      execFileSync(quintBin, [
        "run", join(root, spec.path),
        `--max-steps=${spec.maxSteps}`,
        `--seed=${seed}`,
        `--out-itf=${tmpPath}`,
      ], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
    } catch {
      rmSync(tmpPath, { force: true });
      continue;
    }
    const parsed = JSON.parse(readFileSync(tmpPath, "utf8"));
    candidates.push({ seed, tmpPath, steps: parsed.states.length - 1, tags: tagsFor(spec.name, parsed.states) });
  }
  const selected = [];
  const covered = new Set();
  for (const cand of candidates) {
    if (selected.length >= 4) break;
    if ([...cand.tags].some((t) => !covered.has(t))) {
      selected.push(cand);
      cand.tags.forEach((t) => covered.add(t));
    }
  }
  for (const cand of candidates) {
    if (selected.length >= 4) break;
    if (!selected.includes(cand)) selected.push(cand);
  }
  selected.sort((a, b) => a.seed - b.seed);
  for (const cand of selected) {
    const file = `${spec.name}-seed${cand.seed}.itf.json`;
    renameSync(cand.tmpPath, join(outDir, file));
    traces.push({ file, spec: spec.path, seed: cand.seed, steps: cand.steps });
  }
  for (const cand of candidates) {
    if (!selected.includes(cand)) rmSync(cand.tmpPath, { force: true });
  }
  if (selected.length < 4) {
    throw new Error(`only ${selected.length} traces generated for ${spec.name}`);
  }
}

const manifest = {
  generator: "scripts/gen_itf_traces.mjs",
  command: "QUINT_BIN=quint node scripts/gen_itf_traces.mjs",
  quint_version: version,
  traces,
};
writeFileSync(join(outDir, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
console.log(`quint ${version}: wrote ${traces.length} traces to tests/fixtures/itf`);
