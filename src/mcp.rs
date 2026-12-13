use crate::engine::{AcceptCmd, ArchiveCmd, Command, CommitCmd, Engine, HandInCmd, Job, MergeCmd, OfferCmd, PlanCmd, ReleaseCmd, TakeCmd};
use crate::model::Refusal;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Mutex;

#[derive(Deserialize, JsonSchema)]
struct OrderStage {
    order: String,
    stage: String,
}
#[derive(Deserialize, JsonSchema)]
struct OrderStageSession {
    order: String,
    stage: String,
    session: String,
}
#[derive(Deserialize, JsonSchema)]
struct ReleaseParams {
    order: String,
    stage: String,
    session: String,
    reason: String,
}
#[derive(Deserialize, JsonSchema)]
struct StatusParams {
    order: String,
}
#[derive(Deserialize, JsonSchema)]
struct NextParams {
    line: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct RootParams {
    root: String,
}
#[derive(Deserialize, JsonSchema)]
struct InitParams {
    root: String,
    name: String,
    lines: Vec<String>,
    #[serde(rename = "microOrder", default)]
    micro_order: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct MicroCreateParams {
    slug: String,
    title: String,
    check: String,
    said: String,
    touches: Vec<String>,
    session: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct MicroDoneParams {
    slug: String,
}
#[derive(Deserialize, JsonSchema)]
struct ObserveParams {
    order: Option<String>,
    kind: Option<String>,
    tail: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
struct EmptyParams {}

pub struct WorkServer {
    engine: Mutex<Engine>,
}

fn new_command_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("getrandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn doctor_report(root: &str) -> String {
    let base = std::path::Path::new(root);
    let mut missing: Vec<String> = Vec::new();
    if !base.is_dir() {
        missing.push(format!("{root} 不是目錄"));
    }
    if !base.join(".work-system/config.toml").exists() {
        missing.push(".work-system/config.toml".to_string());
    }
    if !base.join(".work-system-rust").is_dir() {
        missing.push(".work-system-rust".to_string());
    }
    if missing.is_empty() {
        format!("doctor: clean ({root})")
    } else {
        format!("doctor: 缺少 {}", missing.join("、"))
    }
}

#[tool_router(server_handler)]
impl WorkServer {
    fn send(&self, order: &str, command: Command) -> String {
        let mut engine = self.engine.lock().unwrap();
        let job = Job { command_id: new_command_id(), command, order: order.to_string() };
        match engine.send(job) {
            Ok(None) => "ok".to_string(),
            Ok(Some(reason)) => reason,
            Err(e) => e,
        }
    }

    fn board_text(&self, order: &str) -> String {
        let mut engine = self.engine.lock().unwrap();
        let board = engine.board(order);
        if board.is_empty() {
            format!("（單 {order} 尚無任何段）")
        } else {
            board
                .values()
                .map(|t| format!("{} {} owner={} attempt={} outcome={}", t.id, t.state.as_str(), t.owner, t.attempt, t.outcome))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    #[tool(name = "work_status", description = "看一張單的派工板（每段狀態、持有者、結果）")]
    fn work_status(&self, Parameters(p): Parameters<StatusParams>) -> String {
        self.board_text(&p.order)
    }

    #[tool(name = "work_next", description = "列出現在能接的段")]
    fn work_next(&self, Parameters(p): Parameters<NextParams>) -> String {
        let line = p.line.clone().unwrap_or_default();
        let mut engine = self.engine.lock().unwrap();
        let mut lines = Vec::new();
        for order in engine.order_ids() {
            let board = engine.board(&order);
            for t in board.values() {
                if t.state.as_str() == "ready" && (line.is_empty() || t.line == line) {
                    lines.push(format!("{order}:{} ready", t.id));
                }
            }
        }
        if lines.is_empty() {
            "（目前沒有能接的段）".to_string()
        } else {
            lines.join("\n")
        }
    }

    #[tool(name = "work_offer", description = "派工給某個會話（offer）")]
    fn work_offer(&self, Parameters(p): Parameters<OrderStageSession>) -> String {
        self.send(
            &p.order,
            Command::Offer(OfferCmd { stage: p.stage.clone(), session: p.session.clone(), ..Default::default() }),
        )
    }

    #[tool(name = "work_take", description = "接下一段並簽發段憑證")]
    fn work_take(&self, Parameters(p): Parameters<OrderStageSession>) -> String {
        let attempt = {
            let mut engine = self.engine.lock().unwrap();
            let board = engine.board(&p.order);
            match board.get(&p.stage) {
                Some(t) => t.attempt,
                None => return Refusal::StageMissing { stage: p.stage.clone() }.render(),
            }
        };
        let r = self.send(
            &p.order,
            Command::Take(TakeCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                attempt,
                ..Default::default()
            }),
        );
        if r == "ok" {
            format!("taken attempt={attempt}")
        } else {
            r
        }
    }

    #[tool(name = "work_done", description = "交件（照任務驗收，通過才收）")]
    fn work_done(&self, Parameters(p): Parameters<OrderStage>) -> String {
        let (session, attempt, change) = {
            let mut engine = self.engine.lock().unwrap();
            let board = engine.board(&p.order);
            match board.get(&p.stage) {
                Some(t) => (
                    t.owner.clone(),
                    t.attempt,
                    t.changes.last().cloned().unwrap_or_else(|| "done".to_string()),
                ),
                None => return Refusal::StageMissing { stage: p.stage.clone() }.render(),
            }
        };
        self.send(
            &p.order,
            Command::HandIn(HandInCmd {
                stage: p.stage.clone(),
                session,
                attempt,
                change,
                ..Default::default()
            }),
        )
    }

    #[tool(name = "work_release", description = "把手上的段退回待做（要理由）")]
    fn work_release(&self, Parameters(p): Parameters<ReleaseParams>) -> String {
        let attempt = {
            let mut engine = self.engine.lock().unwrap();
            let board = engine.board(&p.order);
            match board.get(&p.stage) {
                Some(t) => t.attempt,
                None => return Refusal::StageMissing { stage: p.stage.clone() }.render(),
            }
        };
        self.send(
            &p.order,
            Command::Release(ReleaseCmd {
                stage: p.stage.clone(),
                session: p.session.clone(),
                attempt,
                reason: p.reason.clone(),
                ..Default::default()
            }),
        )
    }

    #[tool(name = "work_accept", description = "驗收已交件的段")]
    fn work_accept(&self, Parameters(p): Parameters<OrderStage>) -> String {
        self.send(&p.order, Command::Accept(AcceptCmd { stage: p.stage.clone(), ..Default::default() }))
    }

    #[tool(name = "work_archive", description = "歸檔已合併的段")]
    fn work_archive(&self, Parameters(p): Parameters<OrderStage>) -> String {
        self.settle_inner(&p.order, &p.stage)
    }

    #[tool(name = "work_settle", description = "一次走完交件→驗收→歸檔")]
    fn work_settle(&self, Parameters(p): Parameters<OrderStage>) -> String {
        let done = self.work_done(Parameters(OrderStage { order: p.order.clone(), stage: p.stage.clone() }));
        if done != "ok" {
            return done;
        }
        self.settle_inner(&p.order, &p.stage)
    }

    #[tool(name = "work_doctor", description = "驗證一個專案設定是否就位（doctor）")]
    fn work_doctor(&self, Parameters(p): Parameters<RootParams>) -> String {
        doctor_report(&p.root)
    }

    #[tool(name = "work_init", description = "在指定根目錄產生專案設定與原話庫（init）")]
    fn work_init(&self, Parameters(p): Parameters<InitParams>) -> String {
        let base = std::path::Path::new(&p.root);
        let cfg_dir = base.join(".work-system");
        let eng_dir = base.join(".work-system-rust");
        if let Err(e) = std::fs::create_dir_all(&cfg_dir).and_then(|_| std::fs::create_dir_all(&eng_dir)) {
            return format!("init 失敗：{e}");
        }
        let mut body = format!("name = \"{}\"\nlines = [{}]\n", p.name, p.lines.iter().map(|l| format!("\"{l}\"")).collect::<Vec<_>>().join(", "));
        if let Some(micro_order) = &p.micro_order {
            body.push_str(&format!("micro_order = \"{micro_order}\"\n"));
        }
        match std::fs::write(cfg_dir.join("config.toml"), body) {
            Ok(()) => format!("initialized {}", p.root),
            Err(e) => format!("init 失敗：{e}"),
        }
    }

    #[tool(name = "micro_create", description = "開一顆微任務（建檔、排進派工、接單）")]
    fn micro_create(&self, Parameters(p): Parameters<MicroCreateParams>) -> String {
        let session = p.session.clone().unwrap_or_else(|| "micro".to_string());
        let outcome = if p.touches.is_empty() {
            p.title.clone()
        } else {
            format!("{} touches={}", p.title, p.touches.join(","))
        };
        let planned = self.send(
            "micro",
            Command::Plan(PlanCmd {
                stage: p.slug.clone(),
                line: "micro".into(),
                run: p.check.clone(),
                outcome,
                ..Default::default()
            }),
        );
        if planned != "ok" {
            return planned;
        }
        let offered = self.send(
            "micro",
            Command::Offer(OfferCmd { stage: p.slug.clone(), session: session.clone(), ..Default::default() }),
        );
        if offered != "ok" {
            return offered;
        }
        let taken = self.work_take(Parameters(OrderStageSession {
            order: "micro".into(),
            stage: p.slug.clone(),
            session,
        }));
        if taken.starts_with("taken") {
            format!("micro {} taken ({})", p.slug, p.said)
        } else {
            taken
        }
    }

    #[tool(name = "micro_done", description = "完成一顆微任務（跑指定檢查，通過才驗收入庫）")]
    fn micro_done(&self, Parameters(p): Parameters<MicroDoneParams>) -> String {
        let (session, attempt, run) = {
            let mut engine = self.engine.lock().unwrap();
            let board = engine.board("micro");
            match board.get(&p.slug) {
                Some(t) => (t.owner.clone(), t.attempt, t.run.clone()),
                None => return Refusal::StageMissing { stage: p.slug.clone() }.render(),
            }
        };
        let status = std::process::Command::new("sh").arg("-c").arg(&run).status();
        match status {
            Ok(s) if s.success() => {}
            Ok(s) => return format!("檢查失敗（exit {}），不交件", s.code().unwrap_or(-1)),
            Err(e) => return format!("檢查無法執行：{e}"),
        }
        let committed = self.send(
            "micro",
            Command::Commit(CommitCmd {
                stage: p.slug.clone(),
                session: session.clone(),
                attempt,
                change: "micro-done".into(),
                ..Default::default()
            }),
        );
        if committed != "ok" {
            return committed;
        }
        self.send(
            "micro",
            Command::HandIn(HandInCmd {
                stage: p.slug.clone(),
                session,
                attempt,
                change: "micro-done".into(),
                ..Default::default()
            }),
        )
    }

    #[tool(name = "micro_list", description = "列出進行中的微任務")]
    fn micro_list(&self, _p: Parameters<EmptyParams>) -> String {
        let mut engine = self.engine.lock().unwrap();
        let board = engine.board("micro");
        let lines: Vec<String> = board
            .values()
            .filter(|t| t.state.as_str() != "archived" && t.state.as_str() != "done")
            .map(|t| format!("{} {} run={}", t.id, t.state.as_str(), t.run))
            .collect();
        if lines.is_empty() {
            "（沒有進行中的微任務）".to_string()
        } else {
            lines.join("\n")
        }
    }

    #[tool(name = "observe", description = "查引擎現況（序號與板面計數）")]
    fn observe(&self, Parameters(p): Parameters<ObserveParams>) -> String {
        let mut engine = self.engine.lock().unwrap();
        let (seq, orders, stages) = engine.stats();
        let mut text = format!("seq={seq} orders={orders} stages={stages}");
        if let Some(order) = &p.order {
            let board = engine.board(order);
            let all: Vec<String> = board
                .values()
                .map(|t| format!("{} {} kind-filter={}", t.id, t.state.as_str(), p.kind.clone().unwrap_or_default()))
                .collect();
            let skip = p.tail.map(|n| all.len().saturating_sub(n as usize)).unwrap_or(0);
            for line in all.into_iter().skip(skip) {
                text.push_str(&format!("\n{line}"));
            }
        }
        text
    }
}

impl WorkServer {
    fn settle_inner(&self, order: &str, stage: &str) -> String {
        for cmd in [
            Command::Accept(AcceptCmd { stage: stage.to_string(), ..Default::default() }),
            Command::Merge(MergeCmd { stage: stage.to_string(), commit: "mcp-merge".into(), ..Default::default() }),
            Command::Archive(ArchiveCmd { stage: stage.to_string(), ..Default::default() }),
        ] {
            let state = {
                let mut engine = self.engine.lock().unwrap();
                engine.board(order).get(stage).map(|t| t.state.as_str().to_string())
            };
            let need = matches!(
                (&cmd, state.as_deref()),
                (Command::Accept(_), Some("handed_in")) | (Command::Merge(_), Some("merging")) | (Command::Archive(_), Some("done"))
            );
            if need {
                let r = self.send(order, cmd);
                if r != "ok" {
                    return r;
                }
            }
        }
        let state = {
            let mut engine = self.engine.lock().unwrap();
            engine.board(order).get(stage).map(|t| t.state.as_str().to_string())
        };
        match state.as_deref() {
            Some("archived") => "ok".to_string(),
            Some(other) => format!("{stage} 現在是 {other}，還不能歸檔"),
            None => Refusal::StageMissing { stage: stage.to_string() }.render(),
        }
    }
}

pub async fn serve_stdio() -> Result<(), String> {
    use rmcp::ServiceExt;
    let dir = std::env::var("WS_ENGINE_DIR").unwrap_or_else(|_| ".work-system-rust".to_string());
    let engine = Engine::open(std::path::Path::new(&dir), 1000).map_err(|e| e.to_string())?;
    let server = WorkServer { engine: Mutex::new(engine) };
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}

pub fn doctor_report_pub(root: &str) -> String {
    doctor_report(root)
}
