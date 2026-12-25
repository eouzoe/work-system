mod common;
use common::{job, tempdir};

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, CommitCmd, Engine, HandInCmd, MergeCmd, OfferCmd, PlanCmd,
    RejectCmd, TakeCmd, apply_command_signature,
};
use work_system_rust::orderdef::{ChangeDef, ConditionDef, ConditionKind, Deliverable, Direction};

fn example_condition() -> ConditionDef {
    ConditionDef {
        id: "c-test".into(),
        kind: ConditionKind::Example { run: "true".into() },
    }
}

#[test]
fn weak_definition_is_refused_at_the_gate_with_all_violations() {
    let dir = tempdir("weak");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![
            ConditionDef {
                id: "c-doc".into(),
                kind: ConditionKind::Measure {
                    metric: "docs".into(),
                    run: "rg -c 'TODO' README.md".into(),
                    direction: Direction::LowerBetter,
                    bound: 0,
                },
            },
            ConditionDef {
                id: "c-manual".into(),
                kind: ConditionKind::Manual { why: String::new() },
            },
        ],
        deliverables: vec![Deliverable {
            path: "README.md".into(),
            conditions: vec!["c-doc".into()],
        }],
        change_defs: vec![ChangeDef {
            title: "改文件".into(),
            conditions: vec!["c-manual".into()],
        }],
        ..Default::default()
    };
    let reply = engine
        .send(job("900", "p-weak", Command::Plan(plan)))
        .expect("send returns a reply");
    let reason = reply.expect("weak definition must be refused, not planned");
    assert!(
        reason.contains("格式不合格"),
        "reason names the gate: {reason}"
    );
    assert!(
        reason.contains("禁止作證據"),
        "doc-count measure named: {reason}"
    );
    assert!(
        reason.contains("沒寫為什麼"),
        "manual without why named: {reason}"
    );
    assert!(
        reason.contains("沒有執行型條件"),
        "missing execution evidence named: {reason}"
    );
    assert!(
        !engine.board("900").contains_key("s1"),
        "refused stage never reaches the board"
    );
    let _ = engine.close();
}

#[test]
fn manual_only_plan_is_refused_at_the_gate() {
    let dir = tempdir("manual-only");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "".into(),
        outcome: "deliver".into(),
        conditions: vec![ConditionDef {
            id: "c-manual".into(),
            kind: ConditionKind::Manual {
                why: "需要人看".into(),
            },
        }],
        ..Default::default()
    };
    let reply = engine
        .send(job("900", "p-manual", Command::Plan(plan)))
        .expect("send returns a reply");
    let reason = reply.expect("manual-only definition must be refused at plan gate");
    assert!(
        reason.contains("沒有執行型條件"),
        "missing execution named: {reason}"
    );
    assert!(
        !engine.board("900").contains_key("s1"),
        "refused stage never reaches the board"
    );
    let _ = engine.close();
}

#[test]
fn absence_only_prove_passes_with_executed_evidence() {
    let dir = tempdir("absence-only");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), "clean code\n").unwrap();
    let mut engine =
        Engine::open_no_sync(&dir.join(".work-system-rust"), 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        touches: vec!["src/".into()],
        conditions: vec![ConditionDef {
            id: "c-absent".into(),
            kind: ConditionKind::Absence {
                pattern: "TODO".into(),
                paths: vec![dir.join("src").display().to_string()],
            },
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none(),
        "absence-only definition admitted"
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    let reply = engine.prove_and_done("900", "s1").expect("prove");
    assert!(
        reply.is_none(),
        "absence executed evidence passes prove: {reply:?}"
    );
    let quality = engine.board("900")["s1"]
        .quality
        .clone()
        .expect("quality recorded");
    assert!(
        quality.passed.contains("c-absent"),
        "absence id in passed: {quality:?}"
    );
    assert!(
        quality.evidence.contains_key("c-absent"),
        "absence stamp recorded"
    );
    let _ = engine.close();
}

#[test]
fn verdict_plan_without_matrix_refused_and_signed_waiver_admits() {
    let dir = tempdir("verdict-gate");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let base = PlanCmd {
        stage: "verdict".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![example_condition()],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-test".into()],
        }],
        stage_kind: Some("verdict".into()),
        touches: vec!["src/".into()],
        ..Default::default()
    };
    let refused = engine
        .send(job("900", "p-verdict", Command::Plan(base.clone())))
        .expect("plan returns");
    let reason = refused.expect("verdict plan without matrix must refuse");
    assert!(reason.contains("矩陣"), "matrix refusal named: {reason}");
    assert!(
        !engine.board("900").contains_key("verdict"),
        "refused stage never reaches board"
    );
    let mut waived = base;
    waived.waivers = vec![work_system_rust::orderdef::Waiver {
        id: "w-matrix".into(),
        scope: "matrix".into(),
        reason: "單機無法宣告環境矩陣，逐格以全域條件覆蓋".into(),
        signed_by: "accepter-1".into(),
        at: "2026-12-14".into(),
    }];
    let admitted = engine
        .send(job("900", "p-verdict-waived", Command::Plan(waived)))
        .expect("plan returns");
    assert!(
        admitted.is_none(),
        "signed matrix waiver admits plan: {admitted:?}"
    );
    assert!(engine.board("900").contains_key("verdict"));
    let _ = engine.close();
}

#[test]
fn valid_definition_walks_full_lifecycle_and_survives_reopen() {
    let dir = tempdir("valid");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![example_condition()],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-test".into()],
        }],
        change_defs: vec![ChangeDef {
            title: "落格式".into(),
            conditions: vec!["c-test".into()],
        }],
        ..Default::default()
    };
    let steps: Vec<(&str, Command)> = vec![
        ("p1", Command::Plan(plan)),
        (
            "o1",
            Command::Offer(OfferCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        ),
        (
            "t1",
            Command::Take(TakeCmd {
                role: String::new(),
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        ),
        (
            "c1",
            Command::Commit(CommitCmd {
                stage: "s1".into(),
                session: "sess-1".into(),
                attempt: 1,
                change: "chg-1".into(),
                pubkey: String::new(),
                sig: String::new(),
            }),
        ),
    ];
    for (id, cmd) in steps {
        let reply = engine.send(job("900", id, cmd)).expect("send accepted");
        assert!(
            reply.is_none(),
            "step {id} accepted, refusal text must be empty: {reply:?}"
        );
    }
    let handin = HandInCmd {
        stage: "s1".into(),
        session: "sess-1".into(),
        attempt: 1,
        changes: vec![engine.mint_proven("chg-1".into())],
        pubkey: String::new(),
        sig: String::new(),
    };
    let mut accept_cmd = Command::Accept(AcceptCmd {
        stage: "s1".into(),
        session: "judge-1".into(),
        pubkey: String::new(),
        sig: String::new(),
        sealed: Vec::new(),
    });
    apply_command_signature(&[3u8; 32], "a1", "900", &mut accept_cmd);
    for (id, cmd) in [
        ("h1", Command::HandIn(handin)),
        ("a1", accept_cmd),
        (
            "m1",
            Command::Merge(MergeCmd {
                stage: "s1".into(),
                commit: "merge-1".into(),
            }),
        ),
        ("arc1", Command::Archive(ArchiveCmd { stage: "s1".into() })),
    ] {
        let reply = engine.send(job("900", id, cmd)).expect("send accepted");
        assert!(
            reply.is_none(),
            "step {id} accepted, refusal text must be empty: {reply:?}"
        );
    }
    {
        let board = engine.board("900");
        let task = board.get("s1").expect("stage on board");
        assert_eq!(task.state.as_str(), "archived");
        assert_eq!(
            task.conditions,
            vec![example_condition()],
            "declared format rides the board"
        );
        assert_eq!(task.deliverables.len(), 1);
        assert_eq!(task.change_defs.len(), 1);
    }
    engine.close().expect("close");
    drop(engine);

    let mut reopened = (0..50)
        .find_map(|_| match Engine::open_no_sync(&dir, 1_000_000_000) {
            Ok(engine) => Some(engine),
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }
        })
        .expect("reopen after drop releases the segment lock");
    let board = reopened.board("900");
    let task = board.get("s1").expect("stage recovered on board");
    assert_eq!(task.state.as_str(), "archived");
    assert_eq!(
        task.conditions,
        vec![example_condition()],
        "format survives reopen"
    );
    let _ = reopened.close();
}

fn offer_take(
    engine: &mut Engine,
    order: &str,
    stage: &str,
    session: &str,
    attempt: u32,
    tag: &str,
) {
    for (id, cmd) in [
        (
            format!("o{tag}"),
            Command::Offer(OfferCmd {
                stage: stage.into(),
                session: session.into(),
                intent: None,
                pubkey: String::new(),
                sig: String::new(),
            }),
        ),
        (
            format!("t{tag}"),
            Command::Take(TakeCmd {
                role: String::new(),
                stage: stage.into(),
                session: session.into(),
                attempt,
                pubkey: String::new(),
                sig: String::new(),
                workspace: None,
            }),
        ),
    ] {
        let reply = engine.send(job(order, &id, cmd)).expect("step accepted");
        assert!(
            reply.is_none(),
            "step {id} accepted, refusal text must be empty: {reply:?}"
        );
    }
}

#[test]
fn per_condition_failure_blocks_prove() {
    let dir = tempdir("condfail");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let gate_file = dir.join("c-bad-gate");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![
            ConditionDef {
                id: "c-ok".into(),
                kind: ConditionKind::Example { run: "true".into() },
            },
            ConditionDef {
                id: "c-bad".into(),
                kind: ConditionKind::Example {
                    run: format!("test -f {}", gate_file.display()),
                },
            },
        ],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-ok".into(), "c-bad".into()],
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    let refusal = engine
        .prove_and_done("900", "s1")
        .expect("prove returns a reply")
        .expect("failing condition must refuse prove");
    assert!(
        refusal.contains("條件 c-bad 失敗"),
        "named failing condition: {refusal}"
    );
    assert_eq!(
        engine.board("900")["s1"].state.as_str(),
        "taken",
        "stage stays taken, never handed in"
    );
    assert!(
        engine.board("900")["s1"].quality.is_none(),
        "no quality recorded on failed prove"
    );
    std::fs::write(&gate_file, "open").unwrap();
    assert!(
        engine
            .prove_and_done("900", "s1")
            .expect("retry prove returns")
            .is_none(),
        "retry after fixing the condition passes"
    );
    assert_eq!(
        engine.board("900")["s1"].state.as_str(),
        "handed_in",
        "retry hands in from taken"
    );
    let _ = engine.close();
}

#[test]
fn measure_ratchet_blocks_regression_on_repair_loop() {
    let dir = tempdir("ratchet");
    let metric_file = dir.join("metric.txt");
    std::fs::write(&metric_file, "10").unwrap();
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![ConditionDef {
            id: "c-measure".into(),
            kind: ConditionKind::Measure {
                metric: "n".into(),
                run: format!("cat {}", metric_file.display()),
                direction: Direction::LowerBetter,
                bound: 100,
            },
        }],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-measure".into()],
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    assert!(
        engine.prove_and_done("900", "s1").expect("prove").is_none(),
        "first prove passes at n=10"
    );
    {
        let board = engine.board("900");
        let quality = board["s1"].quality.as_ref().expect("quality recorded");
        assert_eq!(quality.metrics.get("n"), Some(&10));
        assert!(quality.passed.contains("c-measure"));
    }
    let rejected = engine
        .send(job(
            "900",
            "rej1",
            Command::Reject(RejectCmd {
                stage: "s1".into(),
                reason: "回來再看".into(),
            }),
        ))
        .expect("reject");
    assert!(rejected.is_none());
    std::fs::write(&metric_file, "20").unwrap();
    offer_take(&mut engine, "900", "s1", "sess-1", 2, "2");
    let refusal = engine
        .prove_and_done("900", "s1")
        .expect("prove returns a reply")
        .expect("regressed metric must refuse");
    assert!(
        refusal.contains("品質棘輪不通過"),
        "ratchet gate named: {refusal}"
    );
    assert!(
        refusal.contains("指標 n 從 10 變成 20"),
        "regression named: {refusal}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
    let _ = engine.close();
}

#[test]
fn measure_ratchet_three_generations_block_regression() {
    let dir = tempdir("ratchet3");
    let metric_file = dir.join("metric.txt");
    std::fs::write(&metric_file, "10").unwrap();
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![ConditionDef {
            id: "c-measure".into(),
            kind: ConditionKind::Measure {
                metric: "n".into(),
                run: format!("cat {}", metric_file.display()),
                direction: Direction::LowerBetter,
                bound: 100,
            },
        }],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-measure".into()],
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    let first = engine.prove_and_done("900", "s1").expect("prove");
    assert!(first.is_none(), "generation 1 passes at n=10: {first:?}");
    assert!(
        engine
            .send(job(
                "900",
                "rej1",
                Command::Reject(RejectCmd {
                    stage: "s1".into(),
                    reason: "回來再看".into()
                })
            ))
            .expect("reject")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 2, "2");
    std::fs::write(&metric_file, "5").unwrap();
    assert!(
        engine.prove_and_done("900", "s1").expect("prove").is_none(),
        "generation 2 improvement passes at n=5"
    );
    assert!(
        engine
            .send(job(
                "900",
                "rej2",
                Command::Reject(RejectCmd {
                    stage: "s1".into(),
                    reason: "回來再看".into()
                })
            ))
            .expect("reject")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 3, "3");
    std::fs::write(&metric_file, "7").unwrap();
    let refusal = engine
        .prove_and_done("900", "s1")
        .expect("prove returns a reply")
        .expect("third-generation regression must refuse");
    assert!(
        refusal.contains("品質棘輪不通過"),
        "ratchet gate named: {refusal}"
    );
    assert!(
        refusal.contains("指標 n 從 5 變成 7"),
        "regression against generation-2 best named: {refusal}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
    std::fs::write(&metric_file, "5").unwrap();
    assert!(
        engine.prove_and_done("900", "s1").expect("prove").is_none(),
        "equal to historical best passes"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
    let _ = engine.close();
}

#[test]
fn purify_gate_blocks_overreach_outside_touches() {
    let ws = tempdir("purify");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("src/a.rs"), "one").unwrap();
    let engine_dir = ws.join(".work-system-rust");
    let mut engine = Engine::open_no_sync(&engine_dir, 1_000_000_000).expect("open engine");
    let mut plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        touches: vec!["src/".into()],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan.clone())))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");

    std::fs::write(ws.join("src/a.rs"), "two").unwrap();
    std::fs::write(ws.join("outside.txt"), "x").unwrap();
    let refusal = engine
        .prove_and_done("900", "s1")
        .expect("prove returns a reply")
        .expect("overreach must refuse");
    assert!(refusal.contains("淨化未過"), "purify gate named: {refusal}");
    assert!(
        refusal.contains("outside.txt"),
        "overreach path named: {refusal}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");

    std::fs::remove_file(ws.join("outside.txt")).unwrap();
    assert!(
        engine.prove_and_done("900", "s1").expect("prove").is_none(),
        "clean diff passes purification"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
    plan.stage = "unused".into();
    let _ = plan;
    let _ = engine.close();
}

#[test]
fn purify_baseline_survives_reopen_and_blocks_overreach() {
    let ws = tempdir("purify-reopen");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("src/a.rs"), "one").unwrap();
    let engine_dir = ws.join(".work-system-rust");
    let mut engine = Engine::open_no_sync(&engine_dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        touches: vec!["src/".into()],
        conditions: vec![ConditionDef {
            id: "c-ok".into(),
            kind: ConditionKind::Example { run: "true".into() },
        }],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-ok".into()],
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    engine
        .checkpoint()
        .expect("checkpoint persists purify baseline");
    drop(engine);
    let mut reopened = Engine::open_no_sync(&engine_dir, 1_000_000_000).expect("reopen engine");
    std::fs::write(ws.join("outside.txt"), "x").unwrap();
    let refusal = reopened
        .prove_and_done("900", "s1")
        .expect("prove returns a reply")
        .expect("overreach after reopen must refuse");
    assert!(refusal.contains("淨化未過"), "purify gate named: {refusal}");
    assert!(
        refusal.contains("outside.txt"),
        "overreach path named: {refusal}"
    );
    assert_eq!(reopened.board("900")["s1"].state.as_str(), "taken");
    std::fs::remove_file(ws.join("outside.txt")).unwrap();
    assert!(
        reopened
            .prove_and_done("900", "s1")
            .expect("prove")
            .is_none(),
        "clean diff passes after reopen"
    );
    assert_eq!(reopened.board("900")["s1"].state.as_str(), "handed_in");
    let _ = reopened.close();
}

#[test]
fn prove_timeout_kills_hanging_check() {
    let dir = tempdir("timeout");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    engine.set_prove_timeout(std::time::Duration::from_secs(1));
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        conditions: vec![ConditionDef {
            id: "c-slow".into(),
            kind: ConditionKind::Example {
                run: "sleep 5".into(),
            },
        }],
        deliverables: vec![Deliverable {
            path: "src/lib.rs".into(),
            conditions: vec!["c-slow".into()],
        }],
        ..Default::default()
    };
    assert!(
        engine
            .send(job("900", "p1", Command::Plan(plan)))
            .expect("plan")
            .is_none()
    );
    offer_take(&mut engine, "900", "s1", "sess-1", 1, "1");
    let started = std::time::Instant::now();
    let refusal = engine
        .prove_and_done("900", "s1")
        .expect("prove returns")
        .expect("timed out prove refused");
    let elapsed = started.elapsed();
    assert!(refusal.contains("逾時"), "timeout named: {refusal}");
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "killed near deadline, took {elapsed:?}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");
    assert!(
        engine.board("900")["s1"].quality.is_none(),
        "no quality recorded on timed-out prove"
    );
    let _ = engine.close();
}

#[test]
fn legacy_plan_without_format_still_accepted() {
    let dir = tempdir("legacy");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = PlanCmd {
        stage: "s1".into(),
        line: "feature".into(),
        run: "true".into(),
        outcome: "deliver".into(),
        ..Default::default()
    };
    let reply = engine
        .send(job("900", "p-legacy", Command::Plan(plan)))
        .expect("send accepted");
    assert!(reply.is_none(), "legacy run-string form keeps working");
    let _ = engine.close();
}
