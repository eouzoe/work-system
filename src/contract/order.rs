//! work-order/v0 validator (T7): Rust port of
//! `dev-archive/design/validate_order.py` so the gate never depends
//! on an external script. Checks mirror the Python validator:
//! schema/id/title/status/goal, sources, unique ids, refs, acyclic
//! dependencies, acceptance shape, and the execution-plan invariants
//! (wave match, lane match, deps strictly in earlier waves,
//! critical_path edges are direct `depends_on` edges).
//!
//! Diagnostics are structured (`code` + message); a mutation such
//! as setting T4.wave=0 in order 262 yields
//! `wave mismatch: task=0 plan=1`.

use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
}

fn diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code: code.to_string(),
        message: message.into(),
    }
}

fn as_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn as_arr<'a>(v: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array)
}

/// String list with strict typing: a non-string element is a
/// diagnostic, never silently dropped (fail-closed on type errors,
/// mirroring the Python validator's `x in tasks` checks).
fn str_list(v: &Value, key: &str, errs: &mut Vec<Diagnostic>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(raw) = v.get(key)
        && !raw.is_array()
    {
        errs.push(diag("TYPE_ERROR", format!("{key} must be an array: {raw}")));
        return out;
    }
    if let Some(arr) = as_arr(v, key) {
        for (i, item) in arr.iter().enumerate() {
            match item.as_str() {
                Some(s) => out.push(s.to_string()),
                None => errs.push(diag(
                    "TYPE_ERROR",
                    format!("{key}[{i}] must be a string: {item}"),
                )),
            }
        }
    }
    out
}

fn collect_ids(items: &[Value], what: &str, errs: &mut Vec<Diagnostic>) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        match as_str(item, "id") {
            Some(id) => {
                map.insert(id.to_string(), i);
            }
            None => errs.push(diag("MISSING_ID", format!("{what} entry {i} missing id"))),
        }
    }
    if map.len() != items.len() {
        errs.push(diag("DUPLICATE_ID", format!("duplicate {what} ids")));
    }
    map
}

/// Validate a parsed work-order document. Empty vec means valid.
pub fn validate_value(d: &Value) -> Vec<Diagnostic> {
    let mut errs: Vec<Diagnostic> = Vec::new();
    let need = |cond: bool, code: &str, msg: &str, errs: &mut Vec<Diagnostic>| {
        if !cond {
            errs.push(diag(code, msg.to_string()));
        }
    };

    need(
        as_str(d, "schema") == Some("work-order/v0"),
        "SCHEMA",
        "schema must be work-order/v0",
        &mut errs,
    );
    need(
        d.get("id")
            .map(|id| {
                let s = id.as_str().unwrap_or("");
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
            })
            .unwrap_or(false),
        "ID_NUMERIC",
        "id must be numeric string",
        &mut errs,
    );
    need(
        as_str(d, "title").is_some_and(|s| !s.is_empty()),
        "TITLE",
        "title required",
        &mut errs,
    );
    need(
        matches!(
            as_str(d, "status"),
            Some("draft" | "ready" | "in_progress" | "done" | "cancelled")
        ),
        "STATUS",
        "invalid status",
        &mut errs,
    );
    need(
        as_str(d, "goal").is_some_and(|s| !s.is_empty()),
        "GOAL",
        "goal required",
        &mut errs,
    );
    let sources = as_arr(d, "sources").cloned().unwrap_or_default();
    need(
        !sources.is_empty(),
        "SOURCES",
        "sources required",
        &mut errs,
    );
    for s in &sources {
        let ok = matches!(as_str(s, "kind"), Some("said" | "cid" | "path" | "url"))
            && as_str(s, "ref").is_some_and(|r| !r.is_empty());
        need(ok, "SOURCE", &format!("bad source {s}"), &mut errs);
    }

    let deliverables = as_arr(d, "deliverables").cloned().unwrap_or_default();
    let dels = collect_ids(&deliverables, "deliverable", &mut errs);
    let acceptance = as_arr(d, "acceptance").cloned().unwrap_or_default();
    let accs = collect_ids(&acceptance, "acceptance", &mut errs);
    need(
        !acceptance.is_empty(),
        "ACCEPTANCE",
        "acceptance required",
        &mut errs,
    );
    for a in &acceptance {
        let id = as_str(a, "id").unwrap_or("?");
        let kind = as_str(a, "kind").unwrap_or("");
        need(
            matches!(kind, "command" | "manual" | "json"),
            "ACCEPTANCE_KIND",
            &format!("bad acceptance kind {id}"),
            &mut errs,
        );
        need(
            as_str(a, "description").is_some_and(|s| !s.is_empty()),
            "ACCEPTANCE_DESC",
            &format!("acceptance {id} missing description"),
            &mut errs,
        );
        if kind == "command" {
            need(
                as_str(a, "run").is_some_and(|s| !s.is_empty()),
                "ACCEPTANCE_RUN",
                &format!("command acceptance {id} missing run"),
                &mut errs,
            );
        }
    }

    let tasks_arr = as_arr(d, "tasks").cloned().unwrap_or_default();
    let tasks = collect_ids(&tasks_arr, "task", &mut errs);
    need(!tasks_arr.is_empty(), "TASKS", "tasks required", &mut errs);
    let task_by_id: HashMap<String, &Value> = tasks_arr
        .iter()
        .filter_map(|t| as_str(t, "id").map(|id| (id.to_string(), t)))
        .collect();
    for t in &tasks_arr {
        let tid = as_str(t, "id").unwrap_or("?");
        need(
            as_str(t, "does").is_some_and(|s| !s.is_empty()),
            "TASK_DOES",
            &format!("task {tid} missing does"),
            &mut errs,
        );
        for x in str_list(t, "deliverable_ids", &mut errs) {
            need(
                dels.contains_key(&x),
                "TASK_REF",
                &format!("task {tid} unknown deliverable {x}"),
                &mut errs,
            );
        }
        for x in str_list(t, "acceptance_ids", &mut errs) {
            need(
                accs.contains_key(&x),
                "TASK_REF",
                &format!("task {tid} unknown acceptance {x}"),
                &mut errs,
            );
        }
        for x in str_list(t, "depends_on", &mut errs) {
            need(
                tasks.contains_key(&x),
                "TASK_REF",
                &format!("task {tid} unknown dep {x}"),
                &mut errs,
            );
        }
    }

    // Cycle check (DFS colors), mirroring the Python validator.
    fn dfs(
        node: &str,
        task_by_id: &HashMap<String, &Value>,
        state: &mut HashMap<String, u8>,
        stack: &mut Vec<String>,
        errs: &mut Vec<Diagnostic>,
    ) {
        state.insert(node.to_string(), 1);
        if let Some(t) = task_by_id.get(node) {
            for m in str_list(t, "depends_on", &mut *errs) {
                if !task_by_id.contains_key(&m) {
                    continue;
                }
                match state.get(&m).copied().unwrap_or(0) {
                    1 => errs.push(diag(
                        "CYCLE",
                        format!(
                            "dependency cycle: {}",
                            stack
                                .iter()
                                .cloned()
                                .chain([m.clone()])
                                .collect::<Vec<_>>()
                                .join(" -> ")
                        ),
                    )),
                    0 => {
                        stack.push(m.clone());
                        dfs(&m, task_by_id, state, stack, errs);
                        stack.pop();
                    }
                    _ => {}
                }
            }
        }
        state.insert(node.to_string(), 2);
    }
    let mut state: HashMap<String, u8> = HashMap::new();
    for tid in task_by_id.keys() {
        if state.get(tid).copied().unwrap_or(0) == 0 {
            let mut stack = vec![tid.clone()];
            dfs(tid, &task_by_id, &mut state, &mut stack, &mut errs);
        }
    }

    // Execution plan: wave/lane match, strict wave order, critical path edges.
    if let Some(plan) = d.get("execution_plan") {
        if !plan.is_object() {
            errs.push(diag(
                "TYPE_ERROR",
                format!("execution_plan must be an object: {plan}"),
            ));
        }
        if let Some(raw) = plan.get("waves")
            && !raw.is_array()
        {
            errs.push(diag(
                "TYPE_ERROR",
                format!("execution_plan.waves must be an array: {raw}"),
            ));
        }
        if let Some(raw) = plan.get("lanes")
            && !raw.is_object()
        {
            errs.push(diag(
                "TYPE_ERROR",
                format!("execution_plan.lanes must be an object: {raw}"),
            ));
        }
        if let Some(raw) = plan.get("critical_path")
            && !raw.is_array()
        {
            errs.push(diag(
                "TYPE_ERROR",
                format!("execution_plan.critical_path must be an array: {raw}"),
            ));
        }
        let mut wave_counts: HashMap<String, usize> = HashMap::new();
        if let Some(waves) = plan.get("waves").and_then(Value::as_array) {
            for w in waves {
                if !w.is_object() {
                    errs.push(diag(
                        "TYPE_ERROR",
                        format!("execution_plan wave entry must be an object: {w}"),
                    ));
                    continue;
                }
                let wn = w.get("wave").and_then(Value::as_i64);
                for tid in str_list(w, "tasks", &mut errs) {
                    *wave_counts.entry(tid.clone()).or_insert(0) += 1;
                    match task_by_id.get(&tid) {
                        None => errs.push(diag(
                            "PLAN_WAVE_TASK",
                            format!("execution_plan wave {wn:?}: unknown task {tid}"),
                        )),
                        Some(t) => match (t.get("wave").and_then(Value::as_i64), wn) {
                            (Some(tw), Some(wn)) => {
                                if tw != wn {
                                    errs.push(diag(
                                        "WAVE_MISMATCH",
                                        format!("task {tid} wave mismatch: task={tw} plan={wn}"),
                                    ));
                                }
                            }
                            _ => errs.push(diag(
                                "WAVE_TYPE",
                                format!(
                                    "task {tid} wave missing or not an integer (plan wave {wn:?})"
                                ),
                            )),
                        },
                    }
                }
            }
        }
        if let Some(lanes) = plan.get("lanes").and_then(Value::as_object) {
            for (lane, tids) in lanes {
                let mut tid_list: Vec<String> = Vec::new();
                if !tids.is_array() {
                    errs.push(diag(
                        "TYPE_ERROR",
                        format!("lanes.{lane} must be an array: {tids}"),
                    ));
                }
                if let Some(arr) = tids.as_array() {
                    for (i, item) in arr.iter().enumerate() {
                        match item.as_str() {
                            Some(s) => tid_list.push(s.to_string()),
                            None => errs.push(diag(
                                "TYPE_ERROR",
                                format!("lanes.{lane}[{i}] must be a string: {item}"),
                            )),
                        }
                    }
                }
                for tid in tid_list {
                    match task_by_id.get(&tid) {
                        None => errs.push(diag(
                            "PLAN_LANE_TASK",
                            format!("lane {lane}: unknown task {tid}"),
                        )),
                        Some(t) => match as_str(t, "lane") {
                            Some(tl) => {
                                if tl != lane {
                                    errs.push(diag(
                                        "LANE_MISMATCH",
                                        format!("task {tid} lane mismatch: task={tl} plan={lane}"),
                                    ));
                                }
                            }
                            None => errs.push(diag(
                                "LANE_TYPE",
                                format!(
                                    "task {tid} lane missing or not a string (plan lane {lane})"
                                ),
                            )),
                        },
                    }
                }
            }
        }
        // With an execution_plan present, every task must carry an
        // integer wave, appear in exactly one wave, and (if a lane
        // field is present) a string lane -- orphan tasks cannot
        // escape type checks by being unlisted.
        for (tid, t) in &task_by_id {
            match t.get("wave") {
                None => errs.push(diag(
                    "WAVE_TYPE",
                    format!("task {tid} wave missing (execution_plan present)"),
                )),
                Some(wv) if wv.as_i64().is_none() => errs.push(diag(
                    "WAVE_TYPE",
                    format!("task {tid} wave must be an integer: {wv}"),
                )),
                _ => {}
            }
            let n = wave_counts.get(tid).copied().unwrap_or(0);
            if n != 1 {
                errs.push(diag(
                    "WAVE_COVERAGE",
                    format!("task {tid} must appear in exactly one wave (found {n})"),
                ));
            }
            if let Some(lv) = t.get("lane")
                && !lv.is_string()
            {
                errs.push(diag(
                    "LANE_TYPE",
                    format!("task {tid} lane must be a string: {lv}"),
                ));
            }
        }
        for (tid, t) in &task_by_id {
            if as_str(t, "status") == Some("done") {
                continue;
            }
            let w = match t.get("wave") {
                None => continue,
                Some(wv) => match wv.as_i64() {
                    Some(w) => w,
                    None => {
                        errs.push(diag(
                            "WAVE_TYPE",
                            format!("task {tid} wave must be an integer: {wv}"),
                        ));
                        continue;
                    }
                },
            };
            for dep in str_list(t, "depends_on", &mut errs) {
                if let Some(dt) = task_by_id.get(&dep)
                    && let Some(wv) = dt.get("wave")
                {
                    match wv.as_i64() {
                        Some(dw) => {
                            if !(dw < w) {
                                errs.push(diag(
                                    "WAVE_ORDER",
                                    format!(
                                        "wave order violated: {tid}({w}) depends on {dep}({dw})"
                                    ),
                                ));
                            }
                        }
                        None => errs.push(diag(
                            "WAVE_TYPE",
                            format!("task {dep} wave must be an integer: {wv}"),
                        )),
                    }
                }
            }
        }
        let mut cp: Vec<String> = Vec::new();
        if let Some(arr) = plan.get("critical_path").and_then(Value::as_array) {
            for (i, item) in arr.iter().enumerate() {
                match item.as_str() {
                    Some(s) => cp.push(s.to_string()),
                    None => errs.push(diag(
                        "TYPE_ERROR",
                        format!("critical_path[{i}] must be a string: {item}"),
                    )),
                }
            }
        }
        for pair in cp.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            match (task_by_id.contains_key(a), task_by_id.get(b)) {
                (true, Some(bt)) => {
                    if !str_list(bt, "depends_on", &mut errs).contains(a) {
                        errs.push(diag(
                            "CRITICAL_PATH_EDGE",
                            format!("critical_path edge {a}->{b} missing in depends_on"),
                        ));
                    }
                }
                _ => errs.push(diag(
                    "CRITICAL_PATH_EDGE",
                    format!("critical_path unknown task {a}->{b}"),
                )),
            }
        }
    }

    let _seen: HashSet<String> = tasks.keys().cloned().collect();
    errs
}

/// Parse JSON text and validate. Parse failures yield one
/// `PARSE_ERROR` diagnostic.
pub fn validate_json(text: &str) -> Vec<Diagnostic> {
    match serde_json::from_str::<Value>(text) {
        Ok(v) => validate_value(&v),
        Err(e) => vec![diag("PARSE_ERROR", format!("invalid JSON: {e}"))],
    }
}
