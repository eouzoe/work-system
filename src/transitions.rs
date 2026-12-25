use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Blocked,
    Ready,
    Offered,
    Taken,
    HandedIn,
    Merging,
    Done,
    Archived,
    Escalated,
}

impl TaskState {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskState::Blocked => "blocked",
            TaskState::Ready => "ready",
            TaskState::Offered => "offered",
            TaskState::Taken => "taken",
            TaskState::HandedIn => "handed_in",
            TaskState::Merging => "merging",
            TaskState::Done => "done",
            TaskState::Archived => "archived",
            TaskState::Escalated => "escalated",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "blocked" => TaskState::Blocked,
            "ready" => TaskState::Ready,
            "offered" => TaskState::Offered,
            "taken" => TaskState::Taken,
            "handed_in" => TaskState::HandedIn,
            "merging" => TaskState::Merging,
            "done" => TaskState::Done,
            "archived" => TaskState::Archived,
            "escalated" => TaskState::Escalated,
            _ => return None,
        })
    }
    pub fn is_settled(&self) -> bool {
        matches!(self, TaskState::Done | TaskState::Archived)
    }
}

pub struct TransitionDef {
    pub command: &'static str,
    pub event: &'static str,
    pub from: &'static [TaskState],
}

pub const TRANSITIONS: &[TransitionDef] = &[
    TransitionDef {
        command: "OfferStage",
        event: "offer",
        from: &[TaskState::Ready],
    },
    TransitionDef {
        command: "TakeStage",
        event: "take",
        from: &[TaskState::Offered],
    },
    TransitionDef {
        command: "CommitChange",
        event: "commit",
        from: &[TaskState::Taken],
    },
    TransitionDef {
        command: "HandIn",
        event: "done",
        from: &[TaskState::Taken],
    },
    TransitionDef {
        command: "AcceptStage",
        event: "accept",
        from: &[TaskState::HandedIn],
    },
    TransitionDef {
        command: "MergeStage",
        event: "merge",
        from: &[TaskState::Merging],
    },
    TransitionDef {
        command: "ArchiveStage",
        event: "archive",
        from: &[TaskState::Done],
    },
    TransitionDef {
        command: "RejectStage",
        event: "reject",
        from: &[TaskState::HandedIn],
    },
    TransitionDef {
        command: "FailMerge",
        event: "merge-fail",
        from: &[TaskState::Merging],
    },
    TransitionDef {
        command: "RepairStage",
        event: "repair",
        from: &[TaskState::Escalated],
    },
    TransitionDef {
        command: "ReleaseStage",
        event: "release",
        from: &[TaskState::Taken, TaskState::Offered],
    },
    TransitionDef {
        command: "ExpireStage",
        event: "expire",
        from: &[TaskState::Offered, TaskState::Taken],
    },
    TransitionDef {
        command: "RetractStage",
        event: "retract",
        from: &[TaskState::Blocked, TaskState::Ready],
    },
];

pub const TASK_STATES: &[TaskState] = &[
    TaskState::Blocked,
    TaskState::Ready,
    TaskState::Offered,
    TaskState::Taken,
    TaskState::HandedIn,
    TaskState::Merging,
    TaskState::Done,
    TaskState::Archived,
    TaskState::Escalated,
];

pub fn legal_from(command: &str) -> &'static [TaskState] {
    TRANSITIONS
        .iter()
        .find(|t| t.command == command)
        .map(|t| t.from)
        .unwrap_or(&[])
}
