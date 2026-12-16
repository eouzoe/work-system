// Derive formal/transitions.json from formal/dispatch.qnt.
//
// The Quint spec is the truth; this script dumps its evaluated tables
// through a one-step quint run (ITF trace) and writes the JSON that
// scripts/gen_transitions.mjs turns into src/transitions.rs.
// Quint binary resolution: $QUINT_BIN, else `quint` on PATH.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const quint = process.env.QUINT_BIN || 'quint';
const tmp = mkdtempSync(join(tmpdir(), 'ws-dispatch-'));
const itfTemplate = join(tmp, 'dispatch-{seq}.itf.json');

const run = spawnSync(
  quint,
  ['run', 'formal/dispatch.qnt', `--out-itf=${itfTemplate}`, '--max-samples=1', '--max-steps=1'],
  { cwd: root, encoding: 'utf8' },
);
if (run.status !== 0) {
  throw new Error(`quint run failed (${run.status}): ${run.stderr || run.stdout}`);
}

const traceFile = readdirSync(tmp).find((f) => f.endsWith('.itf.json'));
if (!traceFile) throw new Error('no ITF trace produced');
const trace = JSON.parse(readFileSync(join(tmp, traceFile), 'utf8'));
const last = trace.states.at(-1);
const transitions = last.tableDump;
const states = last.statesDump;
if (!Array.isArray(transitions) || transitions.length === 0) throw new Error('empty transition dump');
if (!Array.isArray(states) || states.length === 0) throw new Error('empty states dump');
for (const row of transitions) {
  if (typeof row.command !== 'string' || typeof row.event !== 'string' || !Array.isArray(row.from)) {
    throw new Error(`malformed row: ${JSON.stringify(row)}`);
  }
}

const out = {
  source: 'formal/dispatch.qnt via quint ITF dump (scripts/gen_transitions_from_quint.mjs)',
  states,
  transitions,
};
writeFileSync(join(root, 'formal/transitions.json'), JSON.stringify(out, null, 2) + '\n');
console.log(`derived ${transitions.length} transitions, ${states.length} states from dispatch.qnt`);
