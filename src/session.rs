// src/session.rs  – session data structures & file loading

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

// ── Public data structures ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct TodoSummary {
    pub total: usize,
    pub done: usize,
    pub in_progress: usize,
    pub pending: usize,
    pub blocked: usize,
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub cwd: String,
    pub last_modified: f64,
    pub is_active: bool,
    pub active_pids: Vec<u32>,
    pub has_plan: bool,
    pub todo_summary: TodoSummary,
    pub unread_inbox: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TodoStatus {
    InProgress,
    Pending,
    Done,
    Blocked,
    Other(String),
}

impl TodoStatus {
    pub fn from_str(s: &str) -> Self {
        match s {
            "in_progress" => Self::InProgress,
            "pending" => Self::Pending,
            "done" => Self::Done,
            "blocked" => Self::Blocked,
            other => Self::Other(other.to_string()),
        }
    }
    pub fn label(&self) -> &str {
        match self {
            Self::InProgress => "▶  In Progress",
            Self::Pending => "○  Pending",
            Self::Done => "✓  Done",
            Self::Blocked => "✗  Blocked",
            Self::Other(s) => s.as_str(),
        }
    }
    pub fn icon(&self) -> &str {
        match self {
            Self::InProgress => "▶",
            Self::Pending => "○",
            Self::Done => "✓",
            Self::Blocked => "✗",
            Self::Other(_) => "·",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Todo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: TodoStatus,
    pub updated_at: String,
    pub deps: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct InboxEntry {
    pub id: String,
    pub sender_name: String,
    pub sender_type: String,
    pub summary: String,
    pub content: String,
    pub unread: bool,
    pub sent_at: i64,
}

#[derive(Debug, Clone)]
pub struct EventEntry {
    pub event_type: String,
    pub timestamp: String,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct SessionDetail {
    pub id: String,
    pub plan_content: Option<String>,
    pub todos: Vec<Todo>,
    pub inbox: Vec<InboxEntry>,
    pub checkpoints: Option<String>,
    pub events: Vec<EventEntry>,
}

// ── YAML deserialization ───────────────────────────────────────────────────────

#[derive(Debug, Deserialize, Default)]
struct WorkspaceYaml {
    id: Option<String>,
    name: Option<String>,
    summary: Option<String>,
    cwd: Option<String>,
}

// ── Root path ──────────────────────────────────────────────────────────────────

pub fn session_root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".copilot")
        .join("session-state")
}

// ── Session list loading ───────────────────────────────────────────────────────

pub fn load_all_sessions() -> Vec<SessionInfo> {
    let root = session_root();
    if !root.exists() {
        return Vec::new();
    }

    let mut list: Vec<SessionInfo> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| load_session_info(&e.path()))
        .collect();

    list.sort_by(|a, b| {
        session_sort_key(a)
            .cmp(&session_sort_key(b))
            .then_with(|| {
                b.last_modified
                    .partial_cmp(&a.last_modified)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    list
}

/// 0 = working (active + in-progress todos)
/// 1 = connected (active, idle)
/// 2 = inactive (sorted by recency only)
fn session_sort_key(s: &SessionInfo) -> u8 {
    if s.is_active && s.todo_summary.in_progress > 0 {
        0
    } else if s.is_active {
        1
    } else {
        2
    }
}

fn load_session_info(dir: &Path) -> Option<SessionInfo> {
    let workspace_path = dir.join("workspace.yaml");
    if !workspace_path.exists() {
        return None;
    }

    let yaml_str = fs::read_to_string(&workspace_path).ok()?;
    let ws: WorkspaceYaml = serde_yaml::from_str(&yaml_str).unwrap_or_default();

    let last_modified = dir
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    // Active processes from inuse.{PID}.lock files
    let active_pids: Vec<u32> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("inuse.") && n.ends_with(".lock") {
                n.split('.').nth(1).and_then(|s| s.parse().ok())
            } else {
                None
            }
        })
        .collect();

    let has_plan =
        dir.join("plan.md").exists() || dir.join("files").join("plan.md").exists();

    let (todo_summary, unread_inbox) = db_summary(dir);

    let id = ws
        .id
        .unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().to_string());
    let name = ws
        .summary
        .filter(|s| !s.is_empty())
        .or_else(|| ws.name.filter(|s| !s.is_empty()))
        .unwrap_or_else(|| id.chars().take(8).collect());

    Some(SessionInfo {
        id,
        name,
        cwd: ws.cwd.unwrap_or_default(),
        last_modified,
        is_active: !active_pids.is_empty(),
        active_pids,
        has_plan,
        todo_summary,
        unread_inbox,
    })
}

// ── DB helpers (read-only) ─────────────────────────────────────────────────────

fn open_ro(db: &Path) -> Option<Connection> {
    Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .ok()
}

fn db_summary(dir: &Path) -> (TodoSummary, usize) {
    let db_path = dir.join("session.db");
    let Some(conn) = open_ro(&db_path) else {
        return (TodoSummary::default(), 0);
    };

    let mut summary = TodoSummary::default();
    if let Ok(mut stmt) =
        conn.prepare("SELECT status, COUNT(*) FROM todos GROUP BY status")
    {
        let _ = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, usize>(1)?))
        })
        .map(|rows| {
            for (status, count) in rows.filter_map(|r| r.ok()) {
                summary.total += count;
                match status.as_str() {
                    "done" => summary.done += count,
                    "in_progress" => summary.in_progress += count,
                    "pending" => summary.pending += count,
                    "blocked" => summary.blocked += count,
                    _ => {}
                }
            }
        });
    }

    let unread = conn
        .query_row(
            "SELECT COUNT(*) FROM inbox_entries WHERE unread = 1",
            [],
            |row| row.get::<_, usize>(0),
        )
        .unwrap_or(0);

    (summary, unread)
}

// ── Detail loading ─────────────────────────────────────────────────────────────

pub fn load_detail(session_id: &str) -> SessionDetail {
    let dir = session_root().join(session_id);

    SessionDetail {
        id: session_id.to_string(),
        plan_content: read_plan(&dir),
        todos: load_todos(&dir),
        inbox: load_inbox(&dir),
        checkpoints: fs::read_to_string(dir.join("checkpoints").join("index.md")).ok(),
        events: load_events(&dir),
    }
}

pub fn find_plan_path(dir: &Path) -> Option<PathBuf> {
    let candidates = [dir.join("plan.md"), dir.join("files").join("plan.md")];
    candidates.into_iter().find(|p| p.exists())
}

fn read_plan(dir: &Path) -> Option<String> {
    find_plan_path(dir).and_then(|p| fs::read_to_string(p).ok())
}

fn load_todos(dir: &Path) -> Vec<Todo> {
    let db_path = dir.join("session.db");
    let Some(conn) = open_ro(&db_path) else {
        return Vec::new();
    };

    let Ok(mut stmt) = conn.prepare(
        "SELECT id, title, description, status, updated_at FROM todos ORDER BY updated_at DESC",
    ) else {
        return Vec::new();
    };

    let mut todos: Vec<Todo> = stmt
        .query_map([], |row| {
            Ok(Todo {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get::<_, String>(2).unwrap_or_default(),
                status: TodoStatus::from_str(
                    &row.get::<_, String>(3).unwrap_or_default(),
                ),
                updated_at: row.get::<_, String>(4).unwrap_or_default(),
                deps: Vec::new(),
            })
        })
        .ok()
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default();

    // Load all deps in one query
    let mut deps_map: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT todo_id, depends_on FROM todo_deps")
    {
        let _ = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map(|rows| {
                for (todo_id, dep) in rows.filter_map(|r| r.ok()) {
                    deps_map.entry(todo_id).or_default().push(dep);
                }
            });
    }

    for todo in &mut todos {
        todo.deps = deps_map.remove(&todo.id).unwrap_or_default();
    }
    todos
}

fn load_inbox(dir: &Path) -> Vec<InboxEntry> {
    let db_path = dir.join("session.db");
    let Some(conn) = open_ro(&db_path) else {
        return Vec::new();
    };

    let Ok(mut stmt) = conn.prepare(
        "SELECT id, sender_name, sender_type, summary, content, unread, sent_at \
         FROM inbox_entries ORDER BY sent_at DESC LIMIT 60",
    ) else {
        return Vec::new();
    };

    stmt.query_map([], |row| {
        Ok(InboxEntry {
            id: row.get(0)?,
            sender_name: row.get::<_, String>(1).unwrap_or_default(),
            sender_type: row.get::<_, String>(2).unwrap_or_default(),
            summary: row.get::<_, String>(3).unwrap_or_default(),
            content: row.get::<_, String>(4).unwrap_or_default(),
            unread: row.get::<_, bool>(5).unwrap_or(false),
            sent_at: row.get::<_, i64>(6).unwrap_or(0),
        })
    })
    .ok()
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

fn load_events(dir: &Path) -> Vec<EventEntry> {
    let path = dir.join("events.jsonl");
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };

    let lines: Vec<&str> = raw.lines().collect();
    let start = lines.len().saturating_sub(40);

    lines[start..]
        .iter()
        .rev()
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            let event_type = v["type"].as_str().unwrap_or("").to_string();
            if event_type.is_empty() {
                return None;
            }
            let timestamp = v["timestamp"].as_str().unwrap_or("").to_string();
            let data = &v["data"];

            let summary = match event_type.as_str() {
                "assistant.message" => {
                    let tools = data["toolRequests"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|t| t["name"].as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    if !tools.is_empty() {
                        format!("tools: {tools}")
                    } else {
                        data["content"]
                            .as_str()
                            .unwrap_or("")
                            .chars()
                            .take(100)
                            .collect()
                    }
                }
                "user.message" => data["message"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(100)
                    .collect(),
                "tool.execution_start" => format!(
                    "⚙ {}  {}",
                    data["toolName"].as_str().unwrap_or(""),
                    data["intentionSummary"].as_str().unwrap_or("")
                ),
                _ => String::new(),
            };

            Some(EventEntry {
                event_type,
                timestamp,
                summary,
            })
        })
        .collect()
}

// ── Time helpers ───────────────────────────────────────────────────────────────

pub fn time_ago(ts_secs: f64) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let diff = (now - ts_secs).max(0.0) as u64;

    if diff < 60 {
        format!("{diff}s ago")
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}
