//! The agents' task board as the person sees it in File › Info: the tasks in one state at a time,
//! and the person's own withdraw and reassign. These are the person's: no approval is asked.

/// The states the board lists tasks by.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Serialize))]
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), serde(rename_all = "lowercase"))]
pub enum TaskState {
    #[default]
    Offered,
    Claimed,
    Done,
    Failed,
    Withdrawn,
}

impl TaskState {
    pub const ALL: [TaskState; 5] = [TaskState::Offered, TaskState::Claimed, TaskState::Done, TaskState::Failed, TaskState::Withdrawn];

    /// Its name on the board's tabs.
    pub fn label(self) -> &'static str {
        match self {
            TaskState::Offered => "Offered",
            TaskState::Claimed => "Claimed",
            TaskState::Done => "Done",
            TaskState::Failed => "Failed",
            TaskState::Withdrawn => "Withdrawn",
        }
    }

    /// Whether a task in this state can still be withdrawn or reassigned.
    pub fn open(self) -> bool {
        matches!(self, TaskState::Offered | TaskState::Claimed)
    }
}

/// What the person does to a task, sent with the board's next page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")), derive(serde::Serialize))]
pub enum TaskAction {
    Withdraw(i64),
    Reassign { task: i64, session: i64 },
}

/// The person's withdraw or reassign being made: asked first, since it can't be undone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Acting {
    #[default]
    Nothing,
    Withdrawing(i64),
    /// The task, and the session number being typed.
    Reassigning(i64, String),
    /// The person ending a session, asked first: it can't be undone.
    Ending(i64),
}
