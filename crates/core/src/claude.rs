//! Claude Code hooks: reading what a hook receives, passing the short version to
//! the running island, and adding or removing our entries in a settings file.
//! Reference: https://code.claude.com/docs/en/hooks

use serde_json::{Map, Value, json};

/// The argument that makes the program act as a hook instead of an island.
pub const HOOK_ARG: &str = "hook";

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Claude asked to use a tool. `key` identifies the exact call.
    Permission { tool: String, key: u64 },
    /// Claude is waiting for an answer or a prompt.
    Waiting,
    /// A tool ran, so a permission request for the same call was answered.
    ToolRan { tool: String, key: u64 },
    /// Claude finished its turn.
    Finished,
    /// The person answered, or the session closed.
    Cleared,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub session: String,
    pub project: String,
    pub detail: String,
    pub kind: Kind,
    /// The window the session runs in, or 0.
    pub window: u64,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// One line, at most `max` characters.
fn short(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, word) in s.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(word);
        if out.chars().count() > max {
            let mut cut: String = out.chars().take(max - 1).collect();
            cut.push('…');
            return cut;
        }
    }
    out
}

/// A hash of a tool's input that does not depend on key order.
fn fingerprint(v: &Value) -> u64 {
    fn fnv(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
        })
    }
    match v {
        Value::Object(map) => map.iter().fold(1, |h: u64, (k, v)| {
            h.wrapping_add(fnv(k.as_bytes()).rotate_left(17).wrapping_mul(fingerprint(v) | 1))
        }),
        Value::Array(items) => items.iter().fold(2, |h: u64, v| {
            h.wrapping_mul(0x100_0000_01b3).wrapping_add(fingerprint(v))
        }),
        other => fnv(other.to_string().as_bytes()),
    }
}

/// The key for a call. The answers to these two tools change their input, so
/// the input cannot be used to recognise them again.
fn call_key(tool: &str, input: &Value) -> u64 {
    match tool {
        "AskUserQuestion" | "ExitPlanMode" => 0,
        _ => fingerprint(input),
    }
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}

fn describe(tool: &str, input: &Value) -> String {
    let what = match tool {
        "Bash" | "PowerShell" => format!("Run: {}", text(input, "command")),
        "Edit" | "Write" | "NotebookEdit" => {
            let path = match text(input, "file_path") {
                "" => text(input, "notebook_path"),
                path => path,
            };
            format!("Edit {}", file_name(path))
        }
        "Read" => format!("Read {}", file_name(text(input, "file_path"))),
        "WebFetch" => format!("Open {}", text(input, "url")),
        "ExitPlanMode" => "Review the plan".into(),
        "AskUserQuestion" => {
            let question = input.pointer("/questions/0/question").and_then(Value::as_str);
            question.unwrap_or("Claude has a question").into()
        }
        _ => format!("Use {}", tool.rsplit("__").next().unwrap_or(tool)),
    };
    short(&what, 120)
}

/// Reads the JSON a hook receives. Returns `None` for events the island ignores.
pub fn parse_hook(input: &str) -> Option<Event> {
    let v: Value = serde_json::from_str(input).ok()?;
    let tool = text(&v, "tool_name").to_string();
    let tool_input = v.get("tool_input").unwrap_or(&Value::Null);
    let key = call_key(&tool, tool_input);
    let mut detail = String::new();
    let kind = match text(&v, "hook_event_name") {
        "PermissionRequest" => {
            detail = describe(&tool, tool_input);
            Kind::Permission { tool, key }
        }
        "PostToolUse" | "PostToolUseFailure" => Kind::ToolRan { tool, key },
        "Notification" => match text(&v, "notification_type") {
            "permission_prompt"
            | "idle_prompt"
            | "elicitation_dialog"
            | "elicitation_url_dialog"
            | "agent_needs_input" => {
                detail = short(text(&v, "message"), 120);
                Kind::Waiting
            }
            _ => return None,
        },
        "Stop" => {
            // Claude resumes by itself when background work is still running.
            let busy = v.get("background_tasks").and_then(Value::as_array);
            if busy.is_some_and(|tasks| !tasks.is_empty()) {
                return None;
            }
            detail = short(text(&v, "last_assistant_message"), 120);
            Kind::Finished
        }
        "UserPromptSubmit" | "SessionEnd" => Kind::Cleared,
        _ => return None,
    };
    Some(Event {
        session: text(&v, "session_id").into(),
        project: short(file_name(text(&v, "cwd")), 40),
        detail,
        kind,
        window: 0,
    })
}

impl Event {
    /// The form sent from the hook process to the island.
    pub fn encode(&self) -> String {
        let (kind, tool, key) = match &self.kind {
            Kind::Permission { tool, key } => ("permission", tool.as_str(), *key),
            Kind::ToolRan { tool, key } => ("ran", tool.as_str(), *key),
            Kind::Waiting => ("waiting", "", 0),
            Kind::Finished => ("finished", "", 0),
            Kind::Cleared => ("cleared", "", 0),
        };
        json!([
            self.session,
            self.project,
            self.detail,
            kind,
            tool,
            key,
            self.window
        ])
        .to_string()
    }

    pub fn decode(s: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(s).ok()?;
        let str_at = |i: usize| v.get(i).and_then(Value::as_str).map(String::from);
        let num_at = |i: usize| v.get(i).and_then(Value::as_u64);
        let (tool, key) = (str_at(4)?, num_at(5)?);
        Some(Self {
            session: str_at(0)?,
            project: str_at(1)?,
            detail: str_at(2)?,
            kind: match str_at(3)?.as_str() {
                "permission" => Kind::Permission { tool, key },
                "ran" => Kind::ToolRan { tool, key },
                "waiting" => Kind::Waiting,
                "finished" => Kind::Finished,
                "cleared" => Kind::Cleared,
                _ => return None,
            },
            window: num_at(6)?,
        })
    }
}

/// Events to subscribe to: name, matcher, and whether Claude may carry on
/// without waiting for the hook. Tool results are frequent, so they never wait.
const EVENTS: [(&str, Option<&str>, bool); 7] = [
    ("PermissionRequest", None, false),
    (
        "Notification",
        Some("permission_prompt|idle_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input"),
        false,
    ),
    ("PostToolUse", None, true),
    ("PostToolUseFailure", None, true),
    ("UserPromptSubmit", None, false),
    ("Stop", None, false),
    ("SessionEnd", None, false),
];

fn is_ours(hook: &Value) -> bool {
    let command = file_name(text(hook, "command")).to_ascii_lowercase();
    command.starts_with("notch-island") && hook.get("args") == Some(&json!([HOOK_ARG]))
}

fn parse_settings(settings: &str) -> Result<Map<String, Value>, String> {
    let settings = settings.trim_start_matches('\u{feff}').trim();
    if settings.is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(settings) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("the settings file is not a JSON object".into()),
        Err(e) => Err(format!("the settings file is not valid JSON ({e})")),
    }
}

fn remove_ours(root: &mut Map<String, Value>) -> Result<(), String> {
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(());
    };
    let hooks = hooks.as_object_mut().ok_or("\"hooks\" is not an object")?;
    let mut emptied = Vec::new();
    for (event, groups) in hooks.iter_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        let before = groups.len();
        groups.retain_mut(|group| {
            let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let had = list.len();
            list.retain(|hook| !is_ours(hook));
            !(list.is_empty() && had > 0)
        });
        if groups.is_empty() && before > 0 {
            emptied.push(event.clone());
        }
    }
    for event in &emptied {
        hooks.shift_remove(event);
    }
    if hooks.is_empty() && !emptied.is_empty() {
        root.shift_remove("hooks");
    }
    Ok(())
}

fn print(root: Map<String, Value>) -> String {
    let mut out = serde_json::to_string_pretty(&Value::Object(root)).expect("JSON values serialise");
    out.push('\n');
    out
}

/// Returns the settings text with our hooks added, replacing older copies of them.
pub fn connect(settings: &str, program: &str) -> Result<String, String> {
    let mut root = parse_settings(settings)?;
    remove_ours(&mut root)?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().ok_or("\"hooks\" is not an object")?;
    for (event, matcher, background) in EVENTS {
        let mut hook = json!({"type": "command", "command": program, "args": [HOOK_ARG], "timeout": 5});
        if background {
            hook["async"] = json!(true);
        }
        let mut group = Map::new();
        if let Some(matcher) = matcher {
            group.insert("matcher".into(), json!(matcher));
        }
        group.insert("hooks".into(), json!([hook]));
        let groups = hooks.entry(event).or_insert_with(|| json!([]));
        let groups = groups
            .as_array_mut()
            .ok_or(format!("\"{event}\" is not a list"))?;
        groups.push(Value::Object(group));
    }
    Ok(print(root))
}

/// Whether a settings file already contains our hooks.
pub fn is_connected(settings: &str) -> bool {
    let Ok(root) = parse_settings(settings) else {
        return false;
    };
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return false;
    };
    let groups = hooks.values().filter_map(Value::as_array).flatten();
    let entries = groups
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten();
    entries.into_iter().any(is_ours)
}

/// Returns the settings text without our hooks.
pub fn disconnect(settings: &str) -> Result<String, String> {
    let mut root = parse_settings(settings)?;
    remove_ours(&mut root)?;
    Ok(print(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_documented_permission_request() {
        let e = parse_hook(
            r#"{"session_id":"abc123","cwd":"C:\\Users\\me\\my-app","permission_mode":"default",
            "hook_event_name":"PermissionRequest","tool_name":"Bash",
            "tool_input":{"command":"rm -rf\n node_modules","description":"x"}}"#,
        )
        .unwrap();
        assert_eq!(e.project, "my-app");
        assert_eq!(e.detail, "Run: rm -rf node_modules");
        assert_eq!(Event::decode(&e.encode()), Some(e.clone()));

        let ran = parse_hook(
            r#"{"session_id":"abc123","cwd":"/x/my-app","hook_event_name":"PostToolUse","tool_name":"Bash",
            "tool_input":{"description":"x","command":"rm -rf\n node_modules"},"tool_response":{}}"#,
        )
        .unwrap();
        let (Kind::Permission { key: asked, .. }, Kind::ToolRan { key: ran, .. }) = (e.kind, ran.kind) else {
            panic!("wrong kinds");
        };
        assert_eq!(asked, ran, "key order does not matter");
    }

    #[test]
    fn ignores_what_needs_nobody() {
        for input in [
            "not json",
            r#"{"hook_event_name":"Notification","notification_type":"auth_success"}"#,
            r#"{"hook_event_name":"Stop","background_tasks":[{"id":"1"}]}"#,
            r#"{"hook_event_name":"PreToolUse"}"#,
        ] {
            assert_eq!(parse_hook(input), None, "{input}");
        }
    }

    #[test]
    fn long_text_is_cut_on_characters() {
        assert_eq!(short("ééééé", 3), "éé…");
        assert_eq!(short(" a \n b ", 9), "a b");
    }

    const THEIRS: &str = r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]},"env":{"A":"1"}}"#;

    #[test]
    fn connecting_keeps_other_settings_and_is_repeatable() {
        let once = connect(THEIRS, r"C:\old\notch-island.exe").unwrap();
        let twice = connect(&once, r"C:\new\notch-island.exe").unwrap();
        let v: Value = serde_json::from_str(&twice).unwrap();
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
        assert_eq!(
            v["hooks"]["Stop"][1]["hooks"][0]["command"],
            r"C:\new\notch-island.exe"
        );
        assert!(!twice.contains("old"));
        assert_eq!(v["hooks"]["PostToolUse"][0]["hooks"][0]["async"], true);
        assert_eq!(
            v.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["model", "hooks", "env"]
        );
    }

    #[test]
    fn disconnecting_restores_the_original() {
        for original in [THEIRS, r#"{"model":"opus"}"#, "{}"] {
            let connected = connect(original, "notch-island.exe").unwrap();
            assert!(is_connected(&connected) && !is_connected(original));
            let v: Value = serde_json::from_str(&disconnect(&connected).unwrap()).unwrap();
            assert_eq!(v, serde_json::from_str::<Value>(original).unwrap());
        }
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(connect("{oops", "x").is_err());
        assert!(connect(r#"{"hooks":[]}"#, "x").is_err());
        assert!(connect("\u{feff}", "x").is_ok());
    }
}
