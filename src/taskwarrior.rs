// SPDX-License-Identifier: GPL-3.0

use serde::Deserialize;

/// A pending taskwarrior task.
#[derive(Debug, Clone)]
pub struct TaskItem {
    pub uuid: String,
    #[allow(dead_code)]
    pub id: u64,
    pub description: String,
    pub project: Option<String>,
    pub tags: Vec<String>,
    pub active: bool,
    pub elapsed_secs: u64,
}

#[derive(Debug, Deserialize)]
struct RawTask {
    uuid: String,
    id: u64,
    description: String,
    project: Option<String>,
    tags: Option<Vec<String>>,
    status: String,
    start: Option<String>,
}

/// Returns all pending taskwarrior tasks.
/// Filter must come before the command in taskwarrior: `task status:pending export`
pub async fn get_tasks() -> Result<Vec<TaskItem>, String> {
    let output = tokio::process::Command::new("task")
        .args(["status:pending", "export"])
        .output()
        .await
        .map_err(|e| format!("task not found: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        // Return any meaningful error message
        if !stderr.is_empty() {
            return Err(stderr);
        }
        if !stdout.is_empty() {
            return Err(stdout);
        }
        return Ok(vec![]);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.trim().is_empty() || stdout.trim() == "[]" {
        return Ok(vec![]);
    }

    let raw: Vec<RawTask> =
        serde_json::from_str(&stdout).map_err(|e| format!("JSON parse error: {e}"))?;

    let tasks = raw
        .into_iter()
        .map(|r| {
            let is_active = r.start.is_some() || r.status == "started";
            let elapsed_secs = r
                .start
                .as_deref()
                .and_then(crate::timewarrior::parse_timew_start)
                .unwrap_or(0);
            TaskItem {
                uuid: r.uuid,
                id: r.id,
                description: r.description,
                project: r.project,
                tags: r.tags.unwrap_or_default(),
                active: is_active,
                elapsed_secs,
            }
        })
        .collect();

    Ok(tasks)
}

/// Start a taskwarrior task by UUID. Hook integration handles timew automatically.
pub async fn start_task(uuid: String) -> Result<(), String> {
    let output = tokio::process::Command::new("task")
        .args(["rc.confirmation:no", &uuid, "start"])
        .output()
        .await
        .map_err(|e| format!("task not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Stop a taskwarrior task by UUID.
pub async fn stop_task(uuid: String) -> Result<(), String> {
    let output = tokio::process::Command::new("task")
        .args(["rc.confirmation:no", &uuid, "stop"])
        .output()
        .await
        .map_err(|e| format!("task not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Mark a taskwarrior task as done by UUID.
#[allow(dead_code)]
pub async fn done_task(uuid: String) -> Result<(), String> {
    let output = tokio::process::Command::new("task")
        .args(["rc.confirmation:no", &uuid, "done"])
        .output()
        .await
        .map_err(|e| format!("task not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

/// Add a new taskwarrior task with optional space-separated tags.
pub async fn add_task(description: String, tags: String) -> Result<(), String> {
    let mut args = vec!["add".to_string()];
    for tag in tags.split_whitespace() {
        args.push(format!("+{tag}"));
    }
    args.push(description);

    let output = tokio::process::Command::new("task")
        .args(&args)
        .output()
        .await
        .map_err(|e| format!("task not found: {e}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}
