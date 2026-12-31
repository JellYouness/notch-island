//! Hooks of Claude Code and Codex: reading what a hook receives, passing the short
//! version to the running island, and adding or removing our entries in a settings file.
//! References: https://code.claude.com/docs/en/hooks and
//! https://developers.openai.com/codex/hooks

use crate::ask::{self, Ask};
use serde_json::{Map, Value, json};

/// The argument that makes the program act as a hook instead of an island.
pub const HOOK_ARG: &str = "hook";
/// Follows it in Codex's hooks.
pub const CODEX_ARG: &str = "codex";

/// Who a hook belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Agent {
    #[default]
    Claude,
    Codex,
}

impl Agent {
    /// The program that is connected.
    pub fn product(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    /// Claude asked to use a tool. `key` identifies the exact call.
    Permission { tool: String, key: u64 },
    /// Claude is waiting for an answer or a prompt.
    #[default]
    Waiting,
    /// A tool ran, so a permission request for the same call was answered.
    ToolRan { tool: String, key: u64 },
    /// Claude finished its turn.
    Finished,
    /// The person answered, or the session closed.
    Cleared,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub agent: Agent,
    pub session: String,
    pub project: String,
    pub detail: String,
    pub kind: Kind,
    /// The window the session runs in, or 0.
    pub window: u64,
    /// What the island may answer.
    pub ask: Option<Ask>,
    /// The hook's own window, which waits for that answer, or 0.
    pub reply: u64,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// One line, at most `max` characters.
pub(crate) fn short(s: &str, max: usize) -> String {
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
        "AskUserQuestion" | "ExitPlanMode" | "request_user_input" => 0,
        // Codex describes a command differently before and after it runs.
        "Bash" | "PowerShell" | "apply_patch" => fingerprint(input.get("command").unwrap_or(&Value::Null)),
        _ => fingerprint(input),
    }
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
}

pub(crate) fn describe(tool: &str, input: &Value) -> String {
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
        "apply_patch" => "Edit files".into(),
        "AskUserQuestion" | "request_user_input" => {
            let question = input.pointer("/questions/0/question").and_then(Value::as_str);
            question.unwrap_or("There is a question").into()
        }
        _ => format!("Use {}", tool.rsplit("__").next().unwrap_or(tool)),
    };
    short(&what, 120)
}

/// Reads the JSON a hook receives. Returns `None` for events the island ignores.
pub fn parse_hook(v: &Value, agent: Agent) -> Option<Event> {
    let tool = text(v, "tool_name").to_string();
    let tool_input = v.get("tool_input").unwrap_or(&Value::Null);
    let key = call_key(&tool, tool_input);
    let mut detail = String::new();
    let kind = match text(v, "hook_event_name") {
        "PermissionRequest" => {
            detail = describe(&tool, tool_input);
            Kind::Permission { tool, key }
        }
        "PreToolUse" if tool == "request_user_input" => {
            detail = describe(&tool, tool_input);
            Kind::Permission { tool, key }
        }
        "PostToolUse" | "PostToolUseFailure" => Kind::ToolRan { tool, key },
        "Notification" => match text(v, "notification_type") {
            "permission_prompt"
            | "idle_prompt"
            | "elicitation_dialog"
            | "elicitation_url_dialog"
            | "agent_needs_input" => {
                detail = short(text(v, "message"), 120);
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
            detail = short(text(v, "last_assistant_message"), 120);
            Kind::Finished
        }
        "UserPromptSubmit" | "SessionEnd" => Kind::Cleared,
        _ => return None,
    };
    Some(Event {
        session: text(v, "session_id").into(),
        project: short(file_name(text(v, "cwd")), 40),
        detail,
        kind,
        window: 0,
        agent,
        ask: ask::read(v, agent),
        reply: 0,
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
            self.window,
            self.agent == Agent::Codex,
            self.reply,
            self.ask.as_ref().map(Ask::to_json),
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
            agent: if v.get(7).and_then(Value::as_bool) == Some(true) {
                Agent::Codex
            } else {
                Agent::Claude
            },
            reply: num_at(8).unwrap_or(0),
            ask: v.get(9).and_then(Ask::from_json),
        })
    }
}

/// An event to subscribe to.
struct Listen {
    event: &'static str,
    matcher: Option<&'static str>,
    /// Claude may carry on without waiting for the hook. Tool results are frequent,
    /// so they never wait.
    background: bool,
    /// The most seconds the hook may take.
    timeout: u32,
}

const fn listen(event: &'static str, matcher: Option<&'static str>) -> Listen {
    Listen {
        event,
        matcher,
        background: false,
        timeout: 5,
    }
}

const fn behind(event: &'static str) -> Listen {
    Listen {
        background: true,
        ..listen(event, None)
    }
}

/// Waits for the person, who may be away. Claude shows its own question
/// meanwhile, and Codex does as soon as somebody looks at it.
const fn answer(event: &'static str, matcher: Option<&'static str>) -> Listen {
    Listen {
        timeout: 12 * 60 * 60,
        ..listen(event, matcher)
    }
}

const CLAUDE_EVENTS: &[Listen] = &[
    answer("PermissionRequest", None),
    listen(
        "Notification",
        Some("permission_prompt|idle_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input"),
    ),
    behind("PostToolUse"),
    behind("PostToolUseFailure"),
    listen("UserPromptSubmit", None),
    // The island may send the next message.
    answer("Stop", None),
    listen("SessionEnd", None),
];

const CODEX_EVENTS: &[Listen] = &[
    answer("PermissionRequest", None),
    answer("PreToolUse", Some("^request_user_input$")),
    behind("PostToolUse"),
    listen("UserPromptSubmit", None),
    listen("Stop", None),
];

impl Listen {
    /// Our entry for this event.
    fn group(&self, agent: Agent, program: &str) -> Value {
        let mut hook = match agent {
            Agent::Claude => json!({"type": "command", "command": program, "args": [HOOK_ARG]}),
            // Codex takes one line for the system's shell, and has no list of arguments.
            Agent::Codex => {
                json!({"type": "command", "command": format!("{program} {HOOK_ARG} {CODEX_ARG}")})
            }
        };
        hook["timeout"] = json!(self.timeout);
        if self.background {
            hook["async"] = json!(true);
        } else if agent == Agent::Codex && self.timeout > 5 {
            hook["statusMessage"] = json!("Waiting for an answer in Jazeera Notch");
        }
        match self.matcher {
            Some(matcher) => json!({"matcher": matcher, "hooks": [hook]}),
            None => json!({"hooks": [hook]}),
        }
    }
}

fn events(agent: Agent) -> &'static [Listen] {
    match agent {
        Agent::Claude => CLAUDE_EVENTS,
        Agent::Codex => CODEX_EVENTS,
    }
}

/// The program an entry starts, if it is one of ours. The app was called Notch
/// Island before, and an updated copy keeps its file name. The person may also have
/// given this copy a name of their own.
fn our_program(hook: &Value) -> Option<&str> {
    let command = text(hook, "command");
    let program = match hook.get("args") {
        Some(args) => (*args == json!([HOOK_ARG])).then_some(command)?,
        None => command.strip_suffix(&format!(" {HOOK_ARG} {CODEX_ARG}"))?,
    };
    let program = program.trim_matches('"');
    let name = file_name(program).to_ascii_lowercase();
    let known = name.starts_with("notch-island") || name.starts_with("jazeera-notch");
    (known || Some(name) == own_name()).then_some(program)
}

/// The assistant a settings file belongs to, and the name of the file in the same
/// folder that holds its hooks. Nothing if it is not a file of theirs.
pub fn hooks_beside(name: &str) -> Option<(Agent, String)> {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "settings.json" | "settings.local.json" => Some((Agent::Claude, name)),
        "hooks.json" | "config.toml" => Some((Agent::Codex, "hooks.json".into())),
        _ => None,
    }
}

/// What to call a profile, from the name of its folder: ".claude" is the default one
/// and ".claude-work-be5f86" is "Work".
pub fn profile_name(folder: &str) -> String {
    let name = folder.trim_start_matches('.');
    let own = ["claude", "codex"].iter().find_map(|a| name.strip_prefix(a));
    let own = own.map_or(name, |n| n.trim_start_matches('-'));
    if own.is_empty() {
        return "Default".into();
    }
    // Some programs add a random ending.
    let random = |s: &str| {
        s.len() >= 5 && s.chars().all(|c| c.is_ascii_hexdigit()) && s.chars().any(|c| c.is_ascii_digit())
    };
    let own = match own.rsplit_once('-') {
        Some((start, end)) if random(end) => start,
        _ => own,
    };
    let own = own.replace(['-', '_'], " ");
    let mut letters = own.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn own_name() -> Option<String> {
    let path = std::env::current_exe().ok()?;
    Some(path.file_name()?.to_str()?.to_ascii_lowercase())
}

fn is_ours(hook: &Value) -> bool {
    our_program(hook).is_some()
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
pub fn connect(settings: &str, agent: Agent, program: &str) -> Result<String, String> {
    let mut root = parse_settings(settings)?;
    remove_ours(&mut root)?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().ok_or("\"hooks\" is not an object")?;
    for listen in events(agent) {
        let groups = hooks.entry(listen.event).or_insert_with(|| json!([]));
        let groups = groups
            .as_array_mut()
            .ok_or(format!("\"{}\" is not a list", listen.event))?;
        groups.push(listen.group(agent, program));
    }
    Ok(print(root))
}

/// Whether our hooks are there, but written by another version or for a program
/// that has moved.
pub fn is_outdated(settings: &str, agent: Agent, program: &str) -> bool {
    let current = |root: &Map<String, Value>| {
        events(agent).iter().all(|listen| {
            let groups = root.get("hooks").and_then(|h| h.get(listen.event));
            let groups = groups.and_then(Value::as_array);
            groups.is_some_and(|g| g.contains(&listen.group(agent, program)))
        })
    };
    is_connected(settings) && parse_settings(settings).is_ok_and(|root| !current(&root))
}

/// The program that the hooks in a settings file start, if ours are among them.
pub fn connected_program(settings: &str) -> Option<String> {
    let root = parse_settings(settings).ok()?;
    let groups = root
        .get("hooks")?
        .as_object()?
        .values()
        .filter_map(Value::as_array)
        .flatten();
    let mut entries = groups
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten();
    entries.find_map(our_program).map(String::from)
}

pub fn is_connected(settings: &str) -> bool {
    connected_program(settings).is_some()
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

    fn parse(input: &str) -> Option<Event> {
        parse_hook(&serde_json::from_str(input).ok()?, Agent::Claude)
    }

    #[test]
    fn reads_the_documented_permission_request() {
        let e = parse(
            r#"{"session_id":"abc123","cwd":"C:\\Users\\me\\my-app","permission_mode":"default",
            "hook_event_name":"PermissionRequest","tool_name":"Bash",
            "tool_input":{"command":"rm -rf\n node_modules","description":"x"}}"#,
        )
        .unwrap();
        assert_eq!(e.project, "my-app");
        assert_eq!(e.detail, "Run: rm -rf node_modules");
        assert_eq!(Event::decode(&e.encode()), Some(e.clone()));

        let ran = parse(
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
            assert_eq!(parse(input), None, "{input}");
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
        let once = connect(THEIRS, Agent::Claude, r"C:\old\notch-island.exe").unwrap();
        let twice = connect(&once, Agent::Claude, r"C:\new\notch-island.exe").unwrap();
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
        let cases = [THEIRS, r#"{"model":"opus"}"#, "{}"];
        for (original, agent) in cases
            .into_iter()
            .flat_map(|c| [(c, Agent::Claude), (c, Agent::Codex)])
        {
            let connected = connect(original, agent, r"C:\a\notch-island.exe").unwrap();
            assert!(is_connected(&connected) && !is_connected(original));
            let v: Value = serde_json::from_str(&disconnect(&connected).unwrap()).unwrap();
            assert_eq!(v, serde_json::from_str::<Value>(original).unwrap());
        }
    }

    #[test]
    fn a_renamed_copy_knows_its_own_hooks() {
        let program = std::env::current_exe().unwrap();
        for agent in [Agent::Claude, Agent::Codex] {
            let connected = connect("{}", agent, program.to_str().unwrap()).unwrap();
            assert!(is_connected(&connected));
            assert_eq!(disconnect(&connected).unwrap().trim(), "{}");
            let other = connect("{}", agent, r"C:\a\other.exe").unwrap();
            assert!(!is_connected(&other));
        }
    }

    #[test]
    fn a_chosen_file_leads_to_the_hooks() {
        let of = |name| hooks_beside(name).map(|(agent, file)| (agent == Agent::Codex, file));
        assert_eq!(of("Settings.json"), Some((false, "settings.json".into())));
        assert_eq!(of("config.toml"), Some((true, "hooks.json".into())));
        assert_eq!(of("package.json"), None);
    }

    #[test]
    fn profiles_get_readable_names() {
        for (folder, name) in [
            (".claude", "Default"),
            (".codex", "Default"),
            (".claude-work-be5f86", "Work"),
            (".claude-side_project", "Side project"),
            (".claude-decade", "Decade"),
            (".claude-be5f86", "Be5f86"),
            ("goodprint", "Goodprint"),
        ] {
            assert_eq!(profile_name(folder), name);
        }
    }

    #[test]
    fn older_entries_are_noticed() {
        let program = r"C:\a\notch-island.exe";
        for agent in [Agent::Claude, Agent::Codex] {
            let now = connect(THEIRS, agent, program).unwrap();
            assert!(!is_outdated(&now, agent, program));
            assert_eq!(connected_program(&now).as_deref(), Some(program));
            assert!(is_outdated(&now, agent, r"C:\b\notch-island.exe"));
            let before = now.replace(&(12 * 60 * 60).to_string(), "5");
            assert!(is_outdated(&before, agent, program));
            assert!(!is_outdated(THEIRS, agent, program), "nobody asked for them");
        }
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(connect("{oops", Agent::Claude, "x").is_err());
        assert!(connect(r#"{"hooks":[]}"#, Agent::Claude, "x").is_err());
        assert!(connect("\u{feff}", Agent::Claude, "x").is_ok());
    }
}
