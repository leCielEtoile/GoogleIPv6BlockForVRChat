//! ブロック操作の状態遷移。画面や OS に依存しないため、単体でテストできる。

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocking {
    On,
    Off,
}

/// 進行中の操作と、判明しているブロック状態。
/// 初期化前にブロック状態を参照したり、操作を二重に始めたりできない形にしている。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Initializing,
    InitializeFailed,
    Idle(Blocking),
    Working(Blocking),
}

/// VRChat の状態と、それに合わせた操作の要否。
/// 初期化中や処理中の変化は覚えておき、手が空いたときに最新の状態で判断し直す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VRChatLink {
    running: bool,
    pending: bool,
    /// VRChat に合わせて始めた操作が進行中。
    started: bool,
    failures: u32,
}

impl VRChatLink {
    const MAX_RETRIES: u32 = 5;

    pub fn is_running(self) -> bool {
        self.running
    }

    /// VRChat が起動または終了したとき。始めるべき操作を返す。
    pub fn changed(&mut self, running: bool, status: Status) -> Option<Operation> {
        self.running = running;
        self.failures = 0;
        self.retry(status)
    }

    /// 初期化や操作が終わったとき。変化を保留していれば、始めるべき操作を返す。
    /// 保留がなければ何もしないので、利用者が手動で切り替えた状態は変えない。
    pub fn settled(&mut self, status: Status) -> Option<Operation> {
        if !self.pending || !matches!(status, Status::Idle(_)) {
            return None;
        }
        self.pending = false;
        let operation = status.vrchat_operation(self.running);
        self.started = operation.is_some();
        operation
    }

    /// 操作が成功したとき。
    pub fn succeeded(&mut self) {
        self.started = false;
        self.failures = 0;
    }

    /// 操作が失敗したとき。VRChat に合わせて始めた操作なら、再試行までの時間を返す。
    pub fn failed(&mut self) -> Option<Duration> {
        if !std::mem::take(&mut self.started) || self.failures >= Self::MAX_RETRIES {
            return None;
        }
        self.failures += 1;
        Some(retry_delay(self.failures - 1))
    }

    /// 失敗した操作をやり直すとき。始めるべき操作を、その時点の状態で判断し直して返す。
    pub fn retry(&mut self, status: Status) -> Option<Operation> {
        self.pending = true;
        self.settled(status)
    }
}

/// 利用者または VRChat の検出によって始める操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Enable,
    Disable,
    Test,
}

impl Status {
    pub fn blocking(self) -> Option<Blocking> {
        match self {
            Self::Initializing | Self::InitializeFailed => None,
            Self::Idle(blocking) | Self::Working(blocking) => Some(blocking),
        }
    }

    /// 切り替えボタンで始められる操作。
    pub fn toggle_operation(self) -> Option<Operation> {
        match self {
            Self::Idle(Blocking::On) => Some(Operation::Disable),
            Self::Idle(Blocking::Off) => Some(Operation::Enable),
            Self::Initializing | Self::InitializeFailed | Self::Working(_) => None,
        }
    }

    /// 確認ボタンで始められる操作。
    pub fn test_operation(self) -> Option<Operation> {
        match self {
            Self::Idle(Blocking::On) => Some(Operation::Test),
            Self::Idle(Blocking::Off)
            | Self::Initializing
            | Self::InitializeFailed
            | Self::Working(_) => None,
        }
    }

    /// VRChat の起動・終了に合わせて始める操作。
    fn vrchat_operation(self, running: bool) -> Option<Operation> {
        match (self, running) {
            (Self::Idle(Blocking::Off), true) => Some(Operation::Enable),
            (Self::Idle(Blocking::On), false) => Some(Operation::Disable),
            (Self::Idle(_) | Self::Initializing | Self::InitializeFailed | Self::Working(_), _) => {
                None
            }
        }
    }

    pub fn start(self) -> Self {
        match self {
            Self::Idle(blocking) | Self::Working(blocking) => Self::Working(blocking),
            Self::Initializing | Self::InitializeFailed => self,
        }
    }

    /// 操作が状態を変えずに終わったとき(テスト完了、失敗)。
    pub fn finish(self) -> Self {
        match self {
            Self::Idle(blocking) | Self::Working(blocking) => Self::Idle(blocking),
            Self::Initializing | Self::InitializeFailed => self,
        }
    }
}

/// タスクスケジューラなどにある、自動起動の登録。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    None,
    /// v2.0.0 までの `Run` キーの登録。実際には起動しない。
    LegacyRunKey,
    /// このフォルダーで登録済み。
    Here,
    /// 別のフォルダーで登録済み。
    Elsewhere,
    /// 登録されたフォルダーがなくなっている。
    FolderMissing,
    /// 利用者がタスクスケジューラで無効にしている。
    Disabled,
    /// この PC の別の利用者が登録している。
    OtherUser,
}

/// 画面に出す自動起動の状態。確認や変更が終わるまでは、次の変更を始められない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    Busy,
    /// 登録を確認できなかった。
    Unknown,
    Known(Registration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartAction {
    Enable,
    Disable,
    /// 何も変えずに、登録を確認し直す。
    Check,
}

impl AutostartState {
    pub fn is_on(self) -> bool {
        self.toggle() == Some(AutostartAction::Disable)
    }

    /// チェックボックスを押したときの操作。
    pub fn toggle(self) -> Option<AutostartAction> {
        match self {
            Self::Busy | Self::Known(Registration::OtherUser) => None,
            Self::Unknown => Some(AutostartAction::Check),
            Self::Known(
                Registration::None | Registration::LegacyRunKey | Registration::Disabled,
            ) => Some(AutostartAction::Enable),
            Self::Known(
                Registration::Here | Registration::Elsewhere | Registration::FolderMissing,
            ) => Some(AutostartAction::Disable),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Busy => "確認中...",
            Self::Unknown => "確認できませんでした。押すと確認し直します",
            Self::Known(Registration::None | Registration::LegacyRunKey) => {
                "タスクスケジューラに登録し、Program Files に exe をコピーします"
            }
            Self::Known(Registration::Here | Registration::FolderMissing) => {
                "オフにすると、登録とコピーした exe を削除します"
            }
            Self::Known(Registration::Elsewhere) => {
                "別のフォルダーで有効です。変えるにはオフ→オンにします"
            }
            Self::Known(Registration::Disabled) => "タスクスケジューラで無効にされています",
            Self::Known(Registration::OtherUser) => "この PC の別の利用者が登録しています",
        }
    }
}

/// 初期化に失敗した後、自動で再試行するまでの時間。通信が長く途絶えても負荷をかけないよう延ばす。
pub fn retry_delay(failures: u32) -> Duration {
    const MAX: Duration = Duration::from_mins(10);
    Duration::from_secs(10)
        .saturating_mul(2u32.saturating_pow(failures))
        .min(MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Status; 6] = [
        Status::Initializing,
        Status::InitializeFailed,
        Status::Idle(Blocking::On),
        Status::Idle(Blocking::Off),
        Status::Working(Blocking::On),
        Status::Working(Blocking::Off),
    ];

    #[test]
    fn toggles_to_the_opposite_state() {
        assert_eq!(
            Status::Idle(Blocking::On).toggle_operation(),
            Some(Operation::Disable)
        );
        assert_eq!(
            Status::Idle(Blocking::Off).toggle_operation(),
            Some(Operation::Enable)
        );
    }

    #[test]
    fn starts_nothing_unless_idle() {
        for status in ALL {
            if matches!(status, Status::Idle(_)) {
                continue;
            }
            assert_eq!(status.toggle_operation(), None, "{status:?}");
            assert_eq!(status.test_operation(), None, "{status:?}");
            assert_eq!(status.vrchat_operation(true), None, "{status:?}");
            assert_eq!(status.vrchat_operation(false), None, "{status:?}");
        }
    }

    #[test]
    fn tests_only_while_blocking() {
        assert_eq!(
            Status::Idle(Blocking::On).test_operation(),
            Some(Operation::Test)
        );
        assert_eq!(Status::Idle(Blocking::Off).test_operation(), None);
    }

    #[test]
    fn follows_vrchat_only_when_the_state_differs() {
        let on = Status::Idle(Blocking::On);
        let off = Status::Idle(Blocking::Off);
        assert_eq!(off.vrchat_operation(true), Some(Operation::Enable));
        assert_eq!(on.vrchat_operation(false), Some(Operation::Disable));
        assert_eq!(on.vrchat_operation(true), None);
        assert_eq!(off.vrchat_operation(false), None);
    }

    #[test]
    fn applies_changes_detected_while_busy_once_idle() {
        let mut link = VRChatLink::default();
        assert_eq!(link.changed(true, Status::Initializing), None);
        assert_eq!(link.settled(Status::InitializeFailed), None);
        let idle = Status::Idle(Blocking::Off);
        assert_eq!(link.settled(idle), Some(Operation::Enable));
        assert_eq!(link.settled(idle), None);

        assert_eq!(link.changed(false, Status::Working(Blocking::Off)), None);
        assert_eq!(
            link.settled(Status::Idle(Blocking::On)),
            Some(Operation::Disable)
        );
    }

    #[test]
    fn ignores_vrchat_that_started_and_quit_while_busy() {
        let mut link = VRChatLink::default();
        assert_eq!(link.changed(true, Status::Initializing), None);
        assert_eq!(link.changed(false, Status::Initializing), None);
        assert_eq!(link.settled(Status::Idle(Blocking::Off)), None);
    }

    #[test]
    fn respects_manual_changes_while_vrchat_is_running() {
        let mut link = VRChatLink::default();
        assert_eq!(
            link.changed(true, Status::Idle(Blocking::Off)),
            Some(Operation::Enable)
        );
        assert_eq!(link.settled(Status::Idle(Blocking::On)), None);
        // 利用者が手動で無効化した
        assert_eq!(link.settled(Status::Idle(Blocking::Off)), None);
    }

    #[test]
    fn retries_only_failures_of_its_own_operations() {
        let off = Status::Idle(Blocking::Off);
        let mut link = VRChatLink::default();
        assert_eq!(link.failed(), None, "手動の操作");

        assert_eq!(link.changed(true, off), Some(Operation::Enable));
        for attempt in 0..VRChatLink::MAX_RETRIES {
            assert_eq!(link.failed(), Some(retry_delay(attempt)));
            assert_eq!(link.settled(off), None, "待機が終わるまで始めない");
            assert_eq!(link.retry(off), Some(Operation::Enable));
        }
        assert_eq!(link.failed(), None, "回数の上限");

        assert_eq!(link.changed(true, off), Some(Operation::Enable));
        link.succeeded();
        assert_eq!(link.failed(), None);
    }

    #[test]
    fn waits_longer_after_each_failure() {
        assert_eq!(retry_delay(0), Duration::from_secs(10));
        assert_eq!(retry_delay(1), Duration::from_secs(20));
        assert_eq!(retry_delay(20), Duration::from_mins(10));
        assert_eq!(retry_delay(u32::MAX), Duration::from_mins(10));
    }

    #[test]
    fn keeps_the_blocking_state_through_an_operation() {
        for status in ALL {
            assert_eq!(status.start().blocking(), status.blocking());
            assert_eq!(status.start().finish().blocking(), status.blocking());
        }
    }
}
