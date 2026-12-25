use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use work_system_rust::engine::{
    AcceptCmd, ArchiveCmd, Command, CommitCmd, Engine, HandInCmd, Job, MergeCmd, OfferCmd, PlanCmd,
    RefreshCmd, ReleaseCmd, SealCommitCmd, TakeCmd, apply_command_signature, derive_session_seed,
    ed25519_pubkey_hex_from_seed, sealed_commitment,
};
use work_system_rust::orderdef::{Direction, SealedReveal};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn tempdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("ws-auth-test-{}-{}-{}", std::process::id(), tag, n));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn seed(byte: u8) -> [u8; 32] {
    [byte; 32]
}

fn job(id: &str, command: Command) -> Job {
    Job {
        command_id: id.to_string(),
        command,
        order: "900".to_string(),
    }
}

fn signed(seed: [u8; 32], id: &str, mut command: Command) -> Job {
    apply_command_signature(&seed, id, "900", &mut command);
    job(id, command)
}

fn send_ok(engine: &mut Engine, job: Job) {
    let reply = engine.send(job).expect("send accepted");
    assert!(reply.is_none(), "expected ok, got: {reply:?}");
}

fn send_refusal(engine: &mut Engine, job: Job) -> String {
    engine
        .send(job)
        .expect("send accepted")
        .expect("expected refusal")
}

fn plan_cmd(stage: &str) -> Command {
    Command::Plan(PlanCmd {
        stage: stage.to_string(),
        line: "feature".to_string(),
        run: "true".to_string(),
        outcome: "deliver".to_string(),
        ..Default::default()
    })
}

fn offer_cmd(stage: &str, session: &str) -> Command {
    Command::Offer(OfferCmd {
        stage: stage.to_string(),
        session: session.to_string(),
        intent: None,
        pubkey: String::new(),
        sig: String::new(),
    })
}

fn take_cmd(stage: &str, session: &str, attempt: u32) -> Command {
    Command::Take(TakeCmd {
        role: String::new(),
        stage: stage.to_string(),
        session: session.to_string(),
        attempt,
        pubkey: String::new(),
        sig: String::new(),
        workspace: None,
    })
}

fn commit_cmd(stage: &str, session: &str, change: &str) -> Command {
    Command::Commit(CommitCmd {
        stage: stage.to_string(),
        session: session.to_string(),
        attempt: 1,
        change: change.to_string(),
        pubkey: String::new(),
        sig: String::new(),
    })
}

fn setup_taken(engine: &mut Engine, worker: [u8; 32]) {
    send_ok(engine, job("p1", plan_cmd("s1")));
    send_ok(engine, job("o1", offer_cmd("s1", "sess-a")));
    send_ok(engine, signed(worker, "t1", take_cmd("s1", "sess-a", 1)));
}

fn setup_stage(engine: &mut Engine, worker: [u8; 32], stage: &str, prefix: &str) {
    send_ok(engine, job(&format!("{prefix}-p"), plan_cmd(stage)));
    send_ok(
        engine,
        job(&format!("{prefix}-o"), offer_cmd(stage, "sess-a")),
    );
    send_ok(
        engine,
        signed(worker, &format!("{prefix}-t"), take_cmd(stage, "sess-a", 1)),
    );
    send_ok(
        engine,
        signed(
            worker,
            &format!("{prefix}-c"),
            commit_cmd(stage, "sess-a", "change-1"),
        ),
    );
    let handin = Command::HandIn(HandInCmd {
        stage: stage.to_string(),
        session: "sess-a".to_string(),
        attempt: 1,
        changes: vec![engine.mint_proven("change-1".to_string())],
        pubkey: String::new(),
        sig: String::new(),
    });
    send_ok(engine, signed(worker, &format!("{prefix}-h"), handin));
}

#[allow(clippy::too_many_arguments)]
fn seal_stage(
    engine: &mut Engine,
    judge: [u8; 32],
    stage: &str,
    prefix: &str,
    salt: &str,
    run: &str,
    bound: i64,
    metric: &str,
) {
    let commitment = sealed_commitment(salt, run, bound, metric, &Direction::LowerBetter);
    let cmd = Command::SealCommit(SealCommitCmd {
        stage: stage.to_string(),
        id: "sealed-1".to_string(),
        commitment,
        session: "judge-1".to_string(),
        pubkey: String::new(),
        sig: String::new(),
    });
    send_ok(engine, signed(judge, &format!("{prefix}-seal"), cmd));
}

fn reveal(salt: &str, run: &str, bound: i64, metric: &str) -> Vec<SealedReveal> {
    vec![SealedReveal {
        id: "sealed-1".to_string(),
        run: run.to_string(),
        metric: metric.to_string(),
        bound,
        direction: Direction::LowerBetter,
        salt: salt.to_string(),
    }]
}

fn accept_with_sealed(stage: &str, sealed: Vec<SealedReveal>) -> Command {
    Command::Accept(AcceptCmd {
        stage: stage.to_string(),
        session: "judge-1".to_string(),
        pubkey: String::new(),
        sig: String::new(),
        sealed,
    })
}

#[test]
fn forged_signature_and_unsigned_commit_are_refused() {
    let dir = tempdir("forged");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(11);
    let attacker_b = seed(22);
    setup_taken(&mut engine, worker_a);

    let forged = send_refusal(
        &mut engine,
        signed(
            attacker_b,
            "c-forged",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert!(
        forged.contains("簽名驗證失敗"),
        "wrong-key signature refused: {forged}"
    );
    assert!(
        engine.board("900")["s1"].changes.is_empty(),
        "forged commit left no changes"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "taken");

    let unsigned = send_refusal(
        &mut engine,
        job("c-unsigned", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert!(
        unsigned.contains("缺少簽名"),
        "unsigned commit refused: {unsigned}"
    );
    assert!(engine.board("900")["s1"].changes.is_empty());

    send_ok(
        &mut engine,
        signed(worker_a, "c-forged", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert_eq!(
        engine.board("900")["s1"].changes,
        vec!["change-1".to_string()],
        "legitimate resend with same command id succeeds after forgery attempts"
    );

    let handin = Command::HandIn(HandInCmd {
        stage: "s1".to_string(),
        session: "sess-a".to_string(),
        attempt: 1,
        changes: vec![engine.mint_proven("change-1".to_string())],
        pubkey: String::new(),
        sig: String::new(),
    });
    send_ok(&mut engine, signed(worker_a, "h1", handin));
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn expired_credentials_are_refused_on_both_clocks() {
    let dir = tempdir("expired");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(33);
    setup_taken(&mut engine, worker_a);
    let fp = ed25519_pubkey_hex_from_seed(&worker_a);

    let wall_expired = engine.mint_credential_for_test("900", "s1", "sess-a", 1, &fp, 1000, false);
    engine.install_credential_for_test(wall_expired);
    let refused = send_refusal(
        &mut engine,
        signed(
            worker_a,
            "c-exp-wall",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert!(
        refused.contains("憑證已過期"),
        "wall-clock expiry refused: {refused}"
    );
    assert!(engine.board("900")["s1"].changes.is_empty());

    let mono_expired =
        engine.mint_credential_for_test("900", "s1", "sess-a", 1, &fp, 9999999999999, true);
    engine.install_credential_for_test(mono_expired);
    let refused = send_refusal(
        &mut engine,
        signed(
            worker_a,
            "c-exp-mono",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert!(
        refused.contains("憑證已過期"),
        "monotonic expiry refused: {refused}"
    );
    assert!(engine.board("900")["s1"].changes.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn expired_credential_release_succeeds_but_commit_still_refused() {
    let dir = tempdir("expired-release");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(66);
    setup_taken(&mut engine, worker_a);
    let fp = ed25519_pubkey_hex_from_seed(&worker_a);

    let expired = engine.mint_credential_for_test("900", "s1", "sess-a", 1, &fp, 1000, true);
    engine.install_credential_for_test(expired);
    let refused = send_refusal(
        &mut engine,
        signed(
            worker_a,
            "c-exp-rel",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert!(
        refused.contains("憑證已過期"),
        "commit still refused on expiry: {refused}"
    );

    let release = Command::Release(ReleaseCmd {
        stage: "s1".to_string(),
        session: "sess-a".to_string(),
        attempt: 1,
        reason: "credential expired; release to recover".to_string(),
        pubkey: String::new(),
        sig: String::new(),
    });
    send_ok(&mut engine, signed(worker_a, "r-exp", release));
    assert_eq!(engine.board("900")["s1"].state.as_str(), "ready");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn credential_bound_to_other_session_is_refused_at_authorization_layer() {
    let dir = tempdir("wrong-session");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(44);
    let worker_b = seed(55);
    setup_taken(&mut engine, worker_a);
    send_ok(&mut engine, job("p2", plan_cmd("s2")));
    send_ok(&mut engine, job("o2", offer_cmd("s2", "sess-b")));
    send_ok(
        &mut engine,
        signed(worker_b, "t2", take_cmd("s2", "sess-b", 1)),
    );

    let refused = send_refusal(
        &mut engine,
        signed(worker_b, "c-wrong", commit_cmd("s1", "sess-b", "change-1")),
    );
    assert!(
        refused.contains("憑證不屬於此會話"),
        "authorization layer refused: {refused}"
    );
    assert!(
        !refused.contains("簽名驗證失敗"),
        "signature layer passed for legitimate B signature: {refused}"
    );
    assert!(engine.board("900")["s1"].changes.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_hmac_credential_accepts_new_signature() {
    let dir = tempdir("legacy-dual");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(66);
    send_ok(&mut engine, job("p1", plan_cmd("s1")));
    send_ok(&mut engine, job("o1", offer_cmd("s1", "sess-a")));
    send_ok(&mut engine, job("t1", take_cmd("s1", "sess-a", 1)));

    send_ok(&mut engine, job("p2", plan_cmd("s2")));
    send_ok(&mut engine, job("o2", offer_cmd("s2", "sess-a")));
    send_ok(
        &mut engine,
        signed(worker_a, "t2", take_cmd("s2", "sess-a", 1)),
    );

    let unsigned = send_refusal(
        &mut engine,
        job("c-legacy-unsigned", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert!(
        unsigned.contains("缺少簽名"),
        "registered session without signature refused: {unsigned}"
    );

    send_ok(
        &mut engine,
        signed(worker_a, "c-legacy", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert_eq!(
        engine.board("900")["s1"].changes,
        vec!["change-1".to_string()],
        "legacy credential plus new signature passes"
    );
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn self_accept_by_owner_key_and_unsigned_accept_are_refused() {
    let dir = tempdir("self-accept");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(101);
    let judge = seed(102);
    setup_taken(&mut engine, worker_a);
    send_ok(
        &mut engine,
        signed(worker_a, "c1", commit_cmd("s1", "sess-a", "change-1")),
    );
    let handin = Command::HandIn(HandInCmd {
        stage: "s1".to_string(),
        session: "sess-a".to_string(),
        attempt: 1,
        changes: vec![engine.mint_proven("change-1".to_string())],
        pubkey: String::new(),
        sig: String::new(),
    });
    send_ok(&mut engine, signed(worker_a, "h1", handin));

    let unsigned_settle = engine.settle("900", "s1").expect("settle call accepted");
    let unsigned_reason = unsigned_settle.expect("empty settle refused");
    assert!(
        unsigned_reason.contains("缺少簽名"),
        "empty settle channel refused: {unsigned_reason}"
    );

    let accept_cmd = |session: &str| {
        Command::Accept(AcceptCmd {
            stage: "s1".to_string(),
            session: session.to_string(),
            pubkey: String::new(),
            sig: String::new(),
            sealed: Vec::new(),
        })
    };
    let self_refused = send_refusal(
        &mut engine,
        signed(worker_a, "a-self", accept_cmd("sess-a")),
    );
    assert!(
        self_refused.contains("不能自己驗收"),
        "owner-key self-accept refused: {self_refused}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");

    let unsigned = send_refusal(&mut engine, job("a-unsigned", accept_cmd("judge-1")));
    assert!(
        unsigned.contains("缺少簽名"),
        "unsigned accept refused: {unsigned}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");

    send_ok(&mut engine, signed(judge, "a-judge", accept_cmd("judge-1")));
    assert_eq!(engine.board("900")["s1"].state.as_str(), "merging");
    send_ok(
        &mut engine,
        job(
            "m1",
            Command::Merge(MergeCmd {
                stage: "s1".to_string(),
                commit: "merge-1".to_string(),
            }),
        ),
    );
    send_ok(
        &mut engine,
        job(
            "arc1",
            Command::Archive(ArchiveCmd {
                stage: "s1".to_string(),
            }),
        ),
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "archived");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refresh_rotates_credential_and_rejects_forgery() {
    let dir = tempdir("refresh");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker_a = seed(77);
    let attacker_b = seed(88);
    setup_taken(&mut engine, worker_a);

    let refresh_cmd = Command::Refresh(RefreshCmd {
        stage: "s1".to_string(),
        session: "sess-a".to_string(),
        attempt: 1,
        pubkey: String::new(),
        sig: String::new(),
    });
    let forged = send_refusal(
        &mut engine,
        signed(attacker_b, "r-forged", refresh_cmd.clone()),
    );
    assert!(
        forged.contains("簽名驗證失敗"),
        "forged refresh refused: {forged}"
    );

    send_ok(&mut engine, signed(worker_a, "r1", refresh_cmd));
    send_ok(
        &mut engine,
        signed(
            worker_a,
            "c-after-refresh",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert_eq!(
        engine.board("900")["s1"].changes,
        vec!["change-1".to_string()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn held_out_gap_missing_and_commitment_mismatch_are_caught() {
    let dir = tempdir("sealed");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker = seed(201);
    let judge = seed(202);

    setup_stage(&mut engine, worker, "s1", "g1");
    seal_stage(
        &mut engine,
        judge,
        "s1",
        "g1",
        "salt-gap-unique",
        "echo 99",
        10,
        "score",
    );
    let refused = send_refusal(
        &mut engine,
        signed(
            judge,
            "g1-acc",
            accept_with_sealed("s1", reveal("salt-gap-unique", "echo 99", 10, "score")),
        ),
    );
    assert!(
        refused.contains("密封條件未過：sealed-1"),
        "sealed gap caught: {refused}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
    let board_json = serde_json::to_string(&engine.board("900")["s1"]).unwrap();
    assert!(
        !board_json.contains("echo 99"),
        "sealed run hidden from executor board: {board_json}"
    );
    assert!(
        !board_json.contains("salt-gap-unique"),
        "sealed salt hidden from executor board"
    );
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            assert!(
                !bytes.windows(15).any(|w| w == b"salt-gap-unique"),
                "sealed salt not in journal file {}",
                path.display()
            );
            assert!(
                !bytes.windows(7).any(|w| w == b"echo 99"),
                "sealed run not in journal file {}",
                path.display()
            );
        }
    }

    setup_stage(&mut engine, worker, "s2", "g2");
    seal_stage(
        &mut engine,
        judge,
        "s2",
        "g2",
        "salt-missing",
        "echo 5",
        10,
        "score",
    );
    let refused = send_refusal(
        &mut engine,
        signed(judge, "g2-acc", accept_with_sealed("s2", Vec::new())),
    );
    assert!(
        refused.contains("缺少密封證據：sealed-1"),
        "missing sealed evidence caught: {refused}"
    );
    assert_eq!(engine.board("900")["s2"].state.as_str(), "handed_in");

    setup_stage(&mut engine, worker, "s3", "g3");
    seal_stage(
        &mut engine,
        judge,
        "s3",
        "g3",
        "salt-right",
        "echo 5",
        10,
        "score",
    );
    let refused = send_refusal(
        &mut engine,
        signed(
            judge,
            "g3-acc-bad",
            accept_with_sealed("s3", reveal("salt-wrong", "echo 5", 10, "score")),
        ),
    );
    assert!(
        refused.contains("承諾不符"),
        "wrong plaintext caught: {refused}"
    );
    assert_eq!(engine.board("900")["s3"].state.as_str(), "handed_in");
    send_ok(
        &mut engine,
        signed(
            judge,
            "g3-acc",
            accept_with_sealed("s3", reveal("salt-right", "echo 5", 10, "score")),
        ),
    );
    assert_eq!(engine.board("900")["s3"].state.as_str(), "merging");
    let board_s3 = engine.board("900")["s3"]
        .quality
        .as_ref()
        .expect("quality after sealed accept")
        .clone();
    assert_eq!(board_s3.evidence["sealed-1"].origin, "sealed");
    assert_eq!(board_s3.metrics["score"], 5);

    setup_stage(&mut engine, worker, "s4", "g4");
    seal_stage(
        &mut engine,
        judge,
        "s4",
        "g4",
        "salt-pass",
        "echo 3",
        10,
        "score",
    );
    send_ok(
        &mut engine,
        signed(
            judge,
            "g4-acc",
            accept_with_sealed("s4", reveal("salt-pass", "echo 3", 10, "score")),
        ),
    );
    assert_eq!(engine.board("900")["s4"].state.as_str(), "merging");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn derived_session_seed_survives_restart() {
    let dir = tempdir("seed-restart");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let derived_first = engine.session_seed("sess-a").expect("derived seed present");
    let secret_text = std::fs::read_to_string(dir.join("secret")).unwrap();
    let secret_bytes = work_system_rust::engine::hex_decode(&secret_text).unwrap();
    assert_eq!(
        Some(derived_first),
        derive_session_seed(&secret_bytes, "sess-a")
    );
    setup_taken(&mut engine, derived_first);
    engine.close().expect("close");
    drop(engine);

    let mut reopened = Engine::open_no_sync(&dir, 1_000_000_000).expect("reopen engine");
    let derived_second = reopened
        .session_seed("sess-a")
        .expect("derived seed after restart");
    assert_eq!(
        derived_first, derived_second,
        "same-name session derives the same seed after restart"
    );
    send_ok(
        &mut reopened,
        signed(
            derived_second,
            "c-after-restart",
            commit_cmd("s1", "sess-a", "change-1"),
        ),
    );
    assert_eq!(
        reopened.board("900")["s1"].changes,
        vec!["change-1".to_string()]
    );
    let _ = reopened.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn take_with_failed_baseline_scan_is_refused() {
    let dir = tempdir("baseline-fail");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let plan = Command::Plan(PlanCmd {
        stage: "s1".to_string(),
        line: "feature".to_string(),
        run: "true".to_string(),
        outcome: "deliver".to_string(),
        touches: vec!["src/engine.rs".to_string()],
        ..Default::default()
    });
    send_ok(&mut engine, job("p1", plan));
    send_ok(&mut engine, job("o1", offer_cmd("s1", "sess-a")));
    std::fs::remove_dir_all(&dir).expect("remove workspace root to force scan failure");
    let refused = send_refusal(&mut engine, job("t1", take_cmd("s1", "sess-a", 1)));
    assert!(
        refused.contains("淨化基線掃描失敗"),
        "baseline scan failure surfaced at take: {refused}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "offered");
}

#[test]
fn unsigned_seal_commit_is_refused_and_does_not_poison_accept() {
    let dir = tempdir("seal-poison");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker = seed(31);
    let judge = seed(32);
    setup_stage(&mut engine, worker, "s1", "p1");
    let poison = Command::SealCommit(SealCommitCmd {
        stage: "s1".to_string(),
        id: "sealed-1".to_string(),
        commitment: "ab".repeat(32),
        session: "judge-1".to_string(),
        pubkey: String::new(),
        sig: String::new(),
    });
    let refused = send_refusal(&mut engine, job("p1-poison", poison));
    assert!(
        refused.contains("缺少簽名"),
        "unsigned seal refused: {refused}"
    );
    send_ok(
        &mut engine,
        signed(judge, "p1-acc", accept_with_sealed("s1", Vec::new())),
    );
    assert_eq!(
        engine.board("900")["s1"].state.as_str(),
        "merging",
        "no sealed commitment was registered by the unsigned attempt"
    );
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tofu_poison_signed_commit_against_legacy_capability_is_refused() {
    let dir = tempdir("tofu-poison");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let victim = seed(51);
    let attacker = seed(52);
    send_ok(&mut engine, job("p1", plan_cmd("s1")));
    send_ok(&mut engine, job("o1", offer_cmd("s1", "sess-victim")));
    send_ok(&mut engine, job("t1", take_cmd("s1", "sess-victim", 1)));

    let poisoned = send_refusal(
        &mut engine,
        signed(
            attacker,
            "c-poison",
            commit_cmd("s1", "sess-victim", "change-1"),
        ),
    );
    assert!(
        poisoned.contains("簽名驗證失敗"),
        "attacker first-signed commit against legacy capability refused: {poisoned}"
    );
    assert!(
        engine.board("900")["s1"].changes.is_empty(),
        "poison commit left no changes"
    );

    send_ok(&mut engine, job("p2", plan_cmd("s2")));
    send_ok(&mut engine, job("o2", offer_cmd("s2", "sess-victim")));
    send_ok(
        &mut engine,
        signed(victim, "t2", take_cmd("s2", "sess-victim", 1)),
    );
    send_ok(
        &mut engine,
        signed(
            victim,
            "c-legit",
            commit_cmd("s1", "sess-victim", "change-1"),
        ),
    );
    assert_eq!(
        engine.board("900")["s1"].changes,
        vec!["change-1".to_string()],
        "legitimate owner signs after registration"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tofu_v2_capability_binding_allows_only_matching_fp() {
    let dir = tempdir("tofu-binding");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let victim = seed(61);
    let attacker = seed(62);
    send_ok(&mut engine, job("p1", plan_cmd("s1")));
    send_ok(&mut engine, job("o1", offer_cmd("s1", "sess-a")));
    send_ok(
        &mut engine,
        signed(victim, "t1", take_cmd("s1", "sess-a", 1)),
    );

    let poisoned = send_refusal(
        &mut engine,
        signed(attacker, "c-poison", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert!(
        poisoned.contains("簽名驗證失敗"),
        "non-owner key cannot sign under bound session: {poisoned}"
    );
    assert!(engine.board("900")["s1"].changes.is_empty());

    send_ok(
        &mut engine,
        signed(victim, "c-legit", commit_cmd("s1", "sess-a", "change-1")),
    );
    assert_eq!(
        engine.board("900")["s1"].changes,
        vec!["change-1".to_string()],
        "bound owner passes both layers"
    );
    let refused = send_refusal(
        &mut engine,
        signed(attacker, "c-after", commit_cmd("s1", "sess-a", "change-2")),
    );
    assert!(
        refused.contains("簽名驗證失敗"),
        "key rotation after registration refused: {refused}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tampered_sealed_reveal_is_refused_by_signature() {
    let dir = tempdir("reveal-tamper");
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("open engine");
    let worker = seed(41);
    let judge = seed(42);
    setup_stage(&mut engine, worker, "s1", "t1");
    seal_stage(
        &mut engine,
        judge,
        "s1",
        "t1",
        "salt-tamper",
        "echo 5",
        10,
        "score",
    );
    let mut tampered_job = signed(
        judge,
        "t1-acc",
        accept_with_sealed("s1", reveal("salt-tamper", "echo 5", 10, "score")),
    );
    if let Command::Accept(c) = &mut tampered_job.command {
        c.sealed[0].run = "echo 999".to_string();
    }
    let refused = send_refusal(&mut engine, tampered_job);
    assert!(
        refused.contains("簽名驗證失敗"),
        "tampered reveal refused at signature layer: {refused}"
    );
    assert_eq!(engine.board("900")["s1"].state.as_str(), "handed_in");
    let _ = std::fs::remove_dir_all(&dir);
}
