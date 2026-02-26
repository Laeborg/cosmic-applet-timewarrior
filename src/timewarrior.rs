// SPDX-License-Identifier: GPL-3.0

use serde::Deserialize;

/// One active timewarrior tracking interval.
#[derive(Debug, Clone)]
pub struct ActiveInterval {
    pub tags: Vec<String>,
    pub elapsed_secs: u64,
}

/// Current timewarrior status — may contain multiple active intervals.
#[derive(Debug, Clone, Default)]
pub struct TimewStatus {
    pub active_intervals: Vec<ActiveInterval>,
}

impl TimewStatus {
    pub fn is_active(&self) -> bool {
        !self.active_intervals.is_empty()
    }
}

#[derive(Debug, Deserialize)]
struct TimewInterval {
    tags: Option<Vec<String>>,
    start: Option<String>,
    end: Option<String>, // present only for closed intervals
}

/// Returns all currently active timewarrior intervals.
pub async fn get_status() -> Result<TimewStatus, String> {
    // Export all active intervals
    let output = tokio::process::Command::new("timew")
        .args(["export", ":active"])
        .output()
        .await
        .map_err(|e| format!("timew not found: {e}"))?;

    // timew exits non-zero if there is nothing active — treat as empty
    if !output.status.success() {
        return Ok(TimewStatus::default());
    }

    let json_str = String::from_utf8_lossy(&output.stdout);
    let json_str = json_str.trim();
    if json_str.is_empty() || json_str == "[]" {
        return Ok(TimewStatus::default());
    }

    let intervals: Vec<TimewInterval> =
        serde_json::from_str(json_str).map_err(|e| format!("JSON parse error: {e}"))?;

    // Only keep intervals without an end timestamp (truly open/active)
    let active_intervals = intervals
        .into_iter()
        .filter(|i| i.end.is_none())
        .map(|i| ActiveInterval {
            tags: i.tags.unwrap_or_default(),
            elapsed_secs: i.start.as_deref().and_then(parse_timew_start).unwrap_or(0),
        })
        .collect();

    Ok(TimewStatus { active_intervals })
}

/// Parse a timewarrior/taskwarrior timestamp (format: "20250101T120000Z") to elapsed seconds.
pub(crate) fn parse_timew_start(start: &str) -> Option<u64> {
    if start.len() < 15 {
        return None;
    }
    let year: i32 = start[0..4].parse().ok()?;
    let month: u32 = start[4..6].parse().ok()?;
    let day: u32 = start[6..8].parse().ok()?;
    let hour: u32 = start[9..11].parse().ok()?;
    let min: u32 = start[11..13].parse().ok()?;
    let sec: u32 = start[13..15].parse().ok()?;

    let days_from_epoch = days_since_epoch(year, month, day)?;
    let start_secs =
        days_from_epoch * 86400 + hour as u64 * 3600 + min as u64 * 60 + sec as u64;

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();

    Some(now_secs.saturating_sub(start_secs))
}

fn days_since_epoch(year: i32, month: u32, day: u32) -> Option<u64> {
    let mut days: i64 = 0;
    for y in 1970..year {
        days += if is_leap(y) { 366 } else { 365 };
    }
    let month_days = [31u32, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        days += month_days[(m - 1) as usize] as i64;
        if m == 2 && is_leap(year) {
            days += 1;
        }
    }
    days += day as i64 - 1;
    if days < 0 { None } else { Some(days as u64) }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Start timewarrior tracking with given tags (space-separated).
#[allow(dead_code)]
pub async fn start(tags: String) -> Result<(), String> {
    let tag_words: Vec<String> = tags.split_whitespace().map(String::from).collect();
    let mut args = vec!["start".to_string()];
    args.extend(tag_words);

    let output = tokio::process::Command::new("timew")
        .args(&args)
        .output()
        .await
        .map_err(|e| format!("timew not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Stop all active timewarrior tracking.
#[allow(dead_code)]
pub async fn stop() -> Result<(), String> {
    let output = tokio::process::Command::new("timew")
        .arg("stop")
        .output()
        .await
        .map_err(|e| format!("timew not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Annotate the most recent active timewarrior interval (@1).
#[allow(dead_code)]
pub async fn annotate(text: String) -> Result<(), String> {
    let output = tokio::process::Command::new("timew")
        .args(["annotate", "@1", &text])
        .output()
        .await
        .map_err(|e| format!("timew not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Format elapsed seconds as a human-readable string like "1h 23m" or "45m".
pub fn format_elapsed(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{}h {}m", h, m)
    } else {
        format!("{}m", m)
    }
}

/// Summary of tracked time across different time periods.
#[derive(Debug, Clone)]
pub struct TrackedSummary {
    pub today_secs: u64,
    pub yesterday_secs: u64,
    pub week_secs: u64,
    /// (tags, duration_secs) for each interval tracked today — used for per-task breakdown.
    pub today_intervals: Vec<(Vec<String>, u64)>,
}

/// Parse a timewarrior timestamp to absolute Unix seconds (not elapsed).
fn parse_timew_timestamp(s: &str) -> Option<u64> {
    if s.len() < 15 {
        return None;
    }
    let year: i32 = s[0..4].parse().ok()?;
    let month: u32 = s[4..6].parse().ok()?;
    let day: u32 = s[6..8].parse().ok()?;
    let hour: u32 = s[9..11].parse().ok()?;
    let min: u32 = s[11..13].parse().ok()?;
    let sec: u32 = s[13..15].parse().ok()?;
    let days = days_since_epoch(year, month, day)?;
    Some(days * 86400 + hour as u64 * 3600 + min as u64 * 60 + sec as u64)
}

/// Fetch all intervals matching a timew filter, returning (tags, duration_secs) pairs.
async fn fetch_intervals(filter: &str) -> Result<Vec<(Vec<String>, u64)>, String> {
    let output = tokio::process::Command::new("timew")
        .args(["export", filter])
        .output()
        .await
        .map_err(|e| format!("timew not found: {e}"))?;

    if !output.status.success() {
        return Ok(vec![]);
    }

    let json_str = String::from_utf8_lossy(&output.stdout);
    let json_str = json_str.trim();
    if json_str.is_empty() || json_str == "[]" {
        return Ok(vec![]);
    }

    let intervals: Vec<TimewInterval> =
        serde_json::from_str(json_str).map_err(|e| format!("JSON parse error: {e}"))?;

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut result = vec![];
    for interval in intervals {
        let tags = interval.tags.unwrap_or_default();
        let duration = match (&interval.start, &interval.end) {
            (Some(start), Some(end)) => {
                match (parse_timew_timestamp(start), parse_timew_timestamp(end)) {
                    (Some(s), Some(e)) => e.saturating_sub(s),
                    _ => continue,
                }
            }
            (Some(start), None) => {
                // Active interval — use elapsed from now
                match parse_timew_timestamp(start) {
                    Some(s) => now_secs.saturating_sub(s),
                    None => continue,
                }
            }
            _ => continue,
        };
        result.push((tags, duration));
    }
    Ok(result)
}

/// Returns a summary of tracked time for today, yesterday, and this week.
pub async fn get_tracked_summary() -> Result<TrackedSummary, String> {
    let (today_result, yesterday_result, week_result) = tokio::join!(
        fetch_intervals(":today"),
        fetch_intervals(":yesterday"),
        fetch_intervals(":week"),
    );

    let today_intervals = today_result?;
    let yesterday_secs = yesterday_result?.iter().map(|(_, d)| *d).sum();
    let week_secs = week_result?.iter().map(|(_, d)| *d).sum();
    let today_secs = today_intervals.iter().map(|(_, d)| *d).sum();

    Ok(TrackedSummary {
        today_secs,
        yesterday_secs,
        week_secs,
        today_intervals,
    })
}
