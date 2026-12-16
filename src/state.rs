//! ブロック操作の状態遷移。画面や OS に依存しないため、単体でテストできる。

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
    pub fn vrchat_operation(self, running: bool) -> Option<Operation> {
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
    fn keeps_the_blocking_state_through_an_operation() {
        for status in ALL {
            assert_eq!(status.start().blocking(), status.blocking());
            assert_eq!(status.start().finish().blocking(), status.blocking());
        }
    }
}
