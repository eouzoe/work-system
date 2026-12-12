import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');
const data = JSON.parse(readFileSync(join(root, 'formal/transitions.json'), 'utf8'));
const states = data.states;
const rows = data.transitions;
if (!rows?.length || !states?.length) throw new Error('no transitions in formal/transitions.json');

const variant = (s) => s.split('_').map((p) => p[0].toUpperCase() + p.slice(1)).join('');
const out = [
  '// 由 scripts/gen_transitions.mjs 自 formal/transitions.json 生成；改表請改 JSON 並重跑生成，勿手改本檔。',
  'use serde::{Deserialize, Serialize};',
  '',
  '#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]',
  '#[serde(rename_all = "snake_case")]',
  'pub enum TaskState {',
  ...states.map((s) => `    ${variant(s)},`),
  '}',
  '',
  'impl TaskState {',
  '    pub fn as_str(&self) -> &\'static str {',
  '        match self {',
  ...states.map((s) => `            TaskState::${variant(s)} => "${s}",`),
  '        }',
  '    }',
  '    pub fn from_name(s: &str) -> Option<Self> {',
  '        Some(match s {',
  ...states.map((s) => `            "${s}" => TaskState::${variant(s)},`),
  '            _ => return None,',
  '        })',
  '    }',
  '    pub fn is_settled(&self) -> bool { matches!(self, TaskState::Done | TaskState::Archived) }',
  '}',
  '',
  'pub struct TransitionDef { pub command: &\'static str, pub event: &\'static str, pub from: &\'static [TaskState] }',
  '',
  'pub const TRANSITIONS: &[TransitionDef] = &[',
  ...rows.map((r) => `    TransitionDef { command: "${r.command}", event: "${r.event}", from: &[${r.from.map((f) => `TaskState::${variant(f)}`).join(', ')}] },`),
  '];',
  '',
  'pub const TASK_STATES: &[TaskState] = &[',
  ...states.map((s) => `    TaskState::${variant(s)},`),
  '];',
  '',
  'pub fn legal_from(command: &str) -> &\'static [TaskState] {',
  '    TRANSITIONS.iter().find(|t| t.command == command).map(|t| t.from).unwrap_or(&[])',
  '}',
  '',
].join('\n');
writeFileSync(join(root, 'src/transitions.rs'), out);
console.log(`generated ${rows.length} transitions, ${states.length} states`);
