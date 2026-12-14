use work_system_rust::engine::Engine;
use std::path::PathBuf;

fn fixture_dir(name: &str, journal: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ws-journal-fixture-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("journal.log"), journal).unwrap();
    dir
}

#[test]
fn dec13_v2_journal_with_credential_replays() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let dir = fixture_dir("dec13", journal);
    let mut engine = Engine::open_no_sync(&dir, 1_000_000_000).expect("dec13 v2 journal must replay");
    let board = engine.board("141");
    let tech = board.get("tech").expect("141/tech on board");
    assert_ne!(tech.state.as_str(), "taken");
    let _ = engine.close();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tampered_credential_line_is_rejected() {
    let journal = include_str!("fixtures/dec13-v2-journal.log");
    let tampered = journal.replacen("eb68e943b67ddf0f6762667628e8dd71", "eb68e943b67ddf0f6762667628e8dd72", 1);
    assert_ne!(tampered, journal);
    let dir = fixture_dir("tampered", &tampered);
    let result = Engine::open_no_sync(&dir, 1_000_000_000);
    assert!(result.is_err(), "tampered credential payload must break the chain");
    let _ = std::fs::remove_dir_all(&dir);
}
