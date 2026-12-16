use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct LogManager {
    log_dir: PathBuf,
    current_file: PathBuf,
}

impl LogManager {
    pub fn new() -> Self {
        let log_dir = PathBuf::from("Logs");
        fs::create_dir_all(&log_dir).ok();

        let ts = utc_timestamp_str();
        let current_file = log_dir.join(format!("{}_UTC.log", ts));

        let mgr = Self {
            log_dir,
            current_file,
        };
        mgr.rotate_logs();
        mgr.log("ログ開始");
        mgr
    }

    pub fn log(&self, message: &str) {
        let entry = format!("[{} UTC] {}\n", utc_now_str(), message);
        self.append(&entry);
    }

    #[allow(dead_code)]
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
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.current_file)
        {
            f.write_all(text.as_bytes()).ok();
        }
    }

    fn rotate_logs(&self) {
        let Ok(entries) = fs::read_dir(&self.log_dir) else {
            return;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().map_or(false, |ext| ext == "log"))
            .collect();

        files.sort_by_key(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH)
        });
        files.reverse();

        for old in files.iter().skip(4) {
            fs::remove_file(old).ok();
        }
    }
}

fn utc_now_str() -> String {
    utc_format(SystemTime::now())
}

fn utc_timestamp_str() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // yyyyMMdd_HHmmss 形式（簡易実装）
    let s = secs;
    let sec = s % 60;
    let min = (s / 60) % 60;
    let hour = (s / 3600) % 24;
    let days = s / 86400;
    let (y, mo, d) = days_to_ymd(days);
    format!("{:04}{:02}{:02}_{:02}{:02}{:02}", y, mo, d, hour, min, sec)
}

fn utc_format(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let sec = secs % 60;
    let min = (secs / 60) % 60;
    let hour = (secs / 3600) % 24;
    let days = secs / 86400;
    let (y, mo, d) = days_to_ymd(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        y, mo, d, hour, min, sec
    )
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
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}
