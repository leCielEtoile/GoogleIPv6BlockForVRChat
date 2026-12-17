use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// 今回の分を除いて残す、過去のログの数。
const KEPT_OLD_LOGS: usize = 4;

pub struct LogManager {
    /// 作れなかったときは `None`。ログなしで動作を続ける。
    file: Option<Mutex<File>>,
}

impl LogManager {
    pub fn new(data_dir: &Path) -> Self {
        let mgr = Self {
            file: open_log(&data_dir.join("Logs")).map(Mutex::new),
        };
        mgr.log("ログ開始");
        mgr
    }

    pub fn log(&self, message: &str) {
        let entry = format!("[{} UTC] {}\n", utc_now_str(), message);
        self.append(&entry);
    }

    pub fn log_error(&self, message: &str, err: &dyn std::error::Error) {
        let entry = format!(
            "[{} UTC] ERROR: {}\nException: {}\nMessage: {}\n\n",
            utc_now_str(),
            message,
            std::any::type_name_of_val(err),
            err
        );
        self.append(&entry);
    }

    fn append(&self, text: &str) {
        if let Some(mut file) = self.file.as_ref().and_then(|file| file.lock().ok()) {
            file.write_all(text.as_bytes()).ok();
        }
    }
}

/// フォルダーは通常の権限で書き換えられるため、管理者権限で別の場所を操作させられないよう、
/// リンクはたどらず、既存のファイルには書き込まず、自分が作った名前のファイルだけを消す。
fn open_log(dir: &Path) -> Option<File> {
    fs::create_dir_all(dir).ok()?;
    if fs::symlink_metadata(dir).ok()?.is_symlink() {
        return None;
    }
    rotate_logs(dir);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // 同じ秒に作られたファイルがあれば、次の秒の名前を使う
    (now..now + 3).find_map(|secs| {
        OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(dir.join(log_name(secs)))
            .ok()
    })
}

fn rotate_logs(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| is_log_name(name))
        .collect();
    // 名前は作成日時なので、名前の順が新しさの順になる
    names.sort_unstable_by(|a, b| b.cmp(a));
    for name in names.iter().skip(KEPT_OLD_LOGS) {
        fs::remove_file(dir.join(name)).ok();
    }
}

/// `log_name` が作る `yyyyMMdd_HHmmss_UTC.log` の形式かを調べる。
fn is_log_name(name: &str) -> bool {
    name.strip_suffix("_UTC.log").is_some_and(|stamp| {
        stamp.len() == 15
            && stamp.bytes().enumerate().all(|(i, c)| match i {
                8 => c == b'_',
                _ => c.is_ascii_digit(),
            })
    })
}

fn utc_now_str() -> String {
    utc_format(SystemTime::now())
}

fn log_name(secs: u64) -> String {
    let s = secs;
    let sec = s % 60;
    let min = (s / 60) % 60;
    let hour = (s / 3600) % 24;
    let days = s / 86400;
    let (y, mo, d) = days_to_ymd(days);
    format!("{y:04}{mo:02}{d:02}_{hour:02}{min:02}{sec:02}_UTC.log")
}

fn utc_format(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let sec = secs % 60;
    let min = (secs / 60) % 60;
    let hour = (secs / 3600) % 24;
    let days = secs / 86400;
    let (y, mo, d) = days_to_ymd(days);
    format!("{y:04}-{mo:02}-{d:02} {hour:02}:{min:02}:{sec:02}")
}

fn days_to_ymd(mut days: u64) -> (u64, u64, u64) {
    // Unix epoch = 1970-01-01
    let mut year = 1970u64;
    loop {
        let leap = is_leap(year);
        let days_in_year = if leap { 366 } else { 365 };
        if days < days_in_year {
            break;
        }
        days -= days_in_year;
        year += 1;
    }
    let leap = is_leap(year);
    let month_days: [u64; 12] = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1u64;
    for &md in &month_days {
        if days < md {
            break;
        }
        days -= md;
        month += 1;
    }
    (year, month, days + 1)
}

fn is_leap(y: u64) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_five_files_including_the_current_one() {
        let dir = std::env::temp_dir().join(format!("log-test-{}", std::process::id()));
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        for i in 0..8 {
            fs::write(logs.join(format!("20200101_00000{i}_UTC.log")), "").unwrap();
        }
        fs::write(logs.join("other.log"), "").unwrap();
        LogManager::new(&dir);
        let mut names: Vec<_> = fs::read_dir(&logs)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names.len(), KEPT_OLD_LOGS + 2, "{names:?}");
        assert_eq!(names[0], "20200101_000004_UTC.log");
        assert!(names.iter().any(|name| name == "other.log"));
    }

    #[test]
    fn never_follows_a_linked_folder() {
        let dir = std::env::temp_dir().join(format!("log-link-{}", std::process::id()));
        let target = dir.join("target");
        fs::create_dir_all(&target).unwrap();
        for i in 0..8 {
            fs::write(target.join(format!("20200101_00000{i}_UTC.log")), "").unwrap();
        }
        // ジャンクションは管理者でなくても作れる
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([dir.join("Logs"), target.clone()])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());

        let log = LogManager::new(&dir);
        let count = fs::read_dir(&target).unwrap().count();
        fs::remove_dir(dir.join("Logs")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(log.file.is_none());
        assert_eq!(count, 8);
    }

    #[test]
    fn recognizes_only_its_own_file_names() {
        assert!(is_log_name(&log_name(1_700_000_000)));
        for name in ["app.log", "20200101_000000.log", "20200101-000000_UTC.log"] {
            assert!(!is_log_name(name), "{name}");
        }
    }

    #[test]
    fn converts_days_to_dates() {
        assert_eq!(days_to_ymd(0), (1970, 1, 1));
        assert_eq!(days_to_ymd(19_782), (2024, 2, 29));
        assert_eq!(days_to_ymd(20_453), (2025, 12, 31));
        assert_eq!(days_to_ymd(20_454), (2026, 1, 1));
    }
}
