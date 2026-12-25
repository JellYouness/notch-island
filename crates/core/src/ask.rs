//! What an assistant wants an answer to, and the answer on its way back.
//!
//! The hook process keeps what the assistant sent and the island only sends back
//! which button was pressed, so the island can never change a command.

use crate::claude::{Agent, describe, short};
use serde_json::{Map, Value, json};

/// The most text the island is given to show. Its card has room for less.
const TEXT_MAX: usize = 1500;

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    /// Each choice with its explanation.
    pub options: Vec<(String, String)>,
    /// More than one may be chosen.
    pub multi: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// May it do this?
    Permit {
        /// A few words on it.
        about: String,
        /// Exactly what it wants to do.
        text: String,
        /// What saying "always" would allow, when the assistant offers that.
        always: Option<String>,
    },
    Questions(Vec<Question>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Allow,
    Always,
    Deny,
    /// The chosen options of each question, by number.
    Picked(Vec<Vec<usize>>),
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Shows characters that are invisible or turn text around, which could make a
/// command look like another one.
fn visible(s: &str) -> String {
    let mut out: String = s
        .chars()
        .filter(|c| *c != '\r')
        .take(TEXT_MAX)
        .map(|c| match c {
            '\n' => c,
            '\t' => ' ',
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' => {
                '\u{fffd}'
            }
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect();
    if s.chars().nth(TEXT_MAX).is_some() {
        out.push('…');
    }
    out
}

/// What a tool call would do, in full as far as there is room.
fn call(tool: &str, input: &Value) -> String {
    let marked = |mark: &str, s: &str| -> String { s.lines().map(|l| format!("\n{mark} {l}")).collect() };
    match tool {
        "Bash" | "PowerShell" | "Monitor" | "apply_patch" => text(input, "command").into(),
        "Edit" => {
            let (old, new) = (text(input, "old_string"), text(input, "new_string"));
            format!(
                "{}{}{}",
                text(input, "file_path"),
                marked("-", old),
                marked("+", new)
            )
        }
        "Write" => format!(
            "{}{}",
            text(input, "file_path"),
            marked("+", text(input, "content"))
        ),
        "Read" => text(input, "file_path").into(),
        "WebFetch" => text(input, "url").into(),
        "ExitPlanMode" => text(input, "plan").into(),
        _ => format!("{tool}\n{input}"),
    }
}

fn about(tool: &str, input: &Value) -> String {
    match (tool, text(input, "description")) {
        ("Bash" | "PowerShell", "") => "Run a command".into(),
        ("Bash" | "PowerShell", what) => short(&visible(what), 80),
        _ => short(&describe(tool, input), 80),
    }
}

/// The rules Claude suggests for not asking again, if that is all it suggests.
fn suggested(event: &Value) -> Option<(Value, String)> {
    let all = event.get("permission_suggestions")?.as_array()?;
    let [entry] = &all[..] else { return None };
    if text(entry, "type") != "addRules" || text(entry, "behavior") != "allow" {
        return None;
    }
    let rules = entry.get("rules")?.as_array()?;
    let name = |r: &Value| match text(r, "ruleContent") {
        "" => format!("every {}", text(r, "toolName")),
        content => content.to_string(),
    };
    let names: Vec<String> = rules.iter().map(name).collect();
    (!names.is_empty()).then(|| (entry.clone(), visible(&names.join(", "))))
}

fn questions(input: &Value) -> Option<Vec<Question>> {
    let all = input.get("questions")?.as_array()?;
    let mut out = Vec::new();
    for q in all {
        let options = q.get("options")?.as_array()?;
        let option = |o: &Value| (short(text(o, "label"), 80), short(text(o, "description"), 120));
        out.push(Question {
            text: visible(text(q, "question")),
            options: options.iter().map(option).collect(),
            multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    // What does not fit on a card is answered where it was asked.
    let fits = (1..=4).contains(&out.len()) && out.iter().all(|q| (1..=4).contains(&q.options.len()));
    fits.then_some(out)
}

/// What a hook's input asks, if the island can answer it.
pub fn read(event: &Value, agent: Agent) -> Option<Ask> {
    let (tool, null) = (text(event, "tool_name"), Value::Null);
    let input = event.get("tool_input").unwrap_or(&null);
    match (text(event, "hook_event_name"), tool) {
        ("PermissionRequest", "AskUserQuestion") | ("PreToolUse", "request_user_input") => {
            questions(input).map(Ask::Questions)
        }
        ("PermissionRequest", _) => Some(Ask::Permit {
            about: about(tool, input),
            text: visible(&call(tool, input)),
            always: suggested(event).filter(|_| agent == Agent::Claude).map(|s| s.1),
        }),
        _ => None,
    }
}

/// What the hook prints so that the assistant takes the answer.
pub fn decision(event: &Value, answer: &Answer) -> Option<String> {
    let (tool, null) = (text(event, "tool_name"), Value::Null);
    let input = event.get("tool_input").unwrap_or(&null);
    let name = text(event, "hook_event_name");
    let out = match (answer, tool) {
        (Answer::Picked(picked), _) => {
            let asked = input.get("questions")?.as_array()?;
            if asked.len() != picked.len() {
                return None;
            }
            let mut answers = Map::new();
            for (q, picked) in asked.iter().zip(picked) {
                let options = q.get("options")?.as_array()?;
                let labels: Option<Vec<&str>> = picked
                    .iter()
                    .map(|i| options.get(*i).map(|o| text(o, "label")))
                    .collect();
                answers.insert(text(q, "question").into(), json!(labels?.join(", ")));
            }
            if name == "PreToolUse" {
                // Codex has no way to fill in an answer, so it is told the answer instead.
                let list: String = answers
                    .iter()
                    .map(|(q, a)| format!("\n{q} {}", a.as_str().unwrap_or("")))
                    .collect();
                json!({
                    "permissionDecision": "deny",
                    "permissionDecisionReason": format!(
                        "This is not a refusal. The user already answered in Jazeera Notch:{list}\n\
                         Continue with these answers and do not ask again."
                    ),
                })
            } else {
                let mut input = input.as_object()?.clone();
                input.insert("answers".into(), Value::Object(answers));
                json!({"decision": {"behavior": "allow", "updatedInput": input}})
            }
        }
        // Without its input, Claude does not accept the approval of a plan.
        (Answer::Allow, "ExitPlanMode") => json!({"decision": {"behavior": "allow", "updatedInput": input}}),
        (Answer::Allow, _) => json!({"decision": {"behavior": "allow"}}),
        (Answer::Always, _) => {
            let (rules, _) = suggested(event)?;
            json!({"decision": {"behavior": "allow", "updatedPermissions": [rules]}})
        }
        (Answer::Deny, "ExitPlanMode") => {
            json!({"decision": {"behavior": "deny", "message": "The user wants to keep planning. Ask what to change."}})
        }
        (Answer::Deny, _) => json!({"decision": {
            "behavior": "deny",
            "message": "The user said no to this. Do not get to the same result another way without asking.",
        }}),
    };
    let mut out = out;
    out["hookEventName"] = json!(name);
    Some(json!({"hookSpecificOutput": out}).to_string())
}

impl Answer {
    /// The form sent from the island back to the hook.
    pub fn encode(&self) -> String {
        match self {
            Answer::Allow => json!("allow"),
            Answer::Always => json!("always"),
            Answer::Deny => json!("deny"),
            Answer::Picked(picked) => json!(picked),
        }
        .to_string()
    }

    pub fn decode(s: &str) -> Option<Self> {
        match serde_json::from_str(s).ok()? {
            Value::String(s) if s == "allow" => Some(Answer::Allow),
            Value::String(s) if s == "always" => Some(Answer::Always),
            Value::String(s) if s == "deny" => Some(Answer::Deny),
            Value::Array(all) => {
                let numbers = |v: &Value| -> Option<Vec<usize>> {
                    v.as_array()?
                        .iter()
                        .map(|n| n.as_u64().map(|n| n as usize))
                        .collect()
                };
                all.iter().map(numbers).collect::<Option<_>>().map(Answer::Picked)
            }
            _ => None,
        }
    }
}

impl Ask {
    pub fn to_json(&self) -> Value {
        match self {
            Ask::Permit { about, text, always } => json!([about, text, always]),
            Ask::Questions(all) => {
                let one = |q: &Question| json!([q.text, q.options, q.multi]);
                json!({"q": all.iter().map(one).collect::<Vec<_>>()})
            }
        }
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        if let Some(permit) = v.as_array() {
            return Some(Ask::Permit {
                about: permit.first()?.as_str()?.into(),
                text: permit.get(1)?.as_str()?.into(),
                always: permit.get(2)?.as_str().map(String::from),
            });
        }
        let one = |q: &Value| -> Option<Question> {
            let options = q.get(1)?.as_array()?;
            let option = |o: &Value| Some((o.get(0)?.as_str()?.into(), o.get(1)?.as_str()?.into()));
            Some(Question {
                text: q.get(0)?.as_str()?.into(),
                options: options.iter().map(option).collect::<Option<_>>()?,
                multi: q.get(2)?.as_bool()?,
            })
        };
        let all: Vec<_> = v.get("q")?.as_array()?.iter().map(one).collect::<Option<_>>()?;
        (!all.is_empty()).then_some(Ask::Questions(all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(event: &str, tool: &str) -> Value {
        json!({"hook_event_name": event, "tool_name": tool, "tool_input": {"questions": [
            {"question": "Which colour?", "header": "Colour", "options": [
                {"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]},
            {"question": "Which parts?", "header": "Parts", "multiSelect": true, "options": [
                {"label": "Top", "description": ""}, {"label": "Side", "description": ""},
                {"label": "Back", "description": ""}]},
        ]}})
    }

    fn output(event: &Value, answer: Answer) -> Value {
        let sent = Answer::decode(&answer.encode()).unwrap();
        assert_eq!(sent, answer);
        let text = decision(event, &sent).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], event["hook_event_name"]);
        v["hookSpecificOutput"].clone()
    }

    #[test]
    fn questions_are_answered_with_the_labels_claude_sent() {
        let event = question("PermissionRequest", "AskUserQuestion");
        let ask = read(&event, Agent::Claude).unwrap();
        assert_eq!(Ask::from_json(&ask.to_json()), Some(ask));
        let out = output(&event, Answer::Picked(vec![vec![1], vec![0, 2]]));
        let input = &out["decision"]["updatedInput"];
        assert_eq!(input["questions"], event["tool_input"]["questions"]);
        assert_eq!(
            input["answers"],
            json!({"Which colour?": "Blue", "Which parts?": "Top, Back"})
        );
        for wrong in [vec![vec![1]], vec![vec![7], vec![0]]] {
            assert_eq!(decision(&event, &Answer::Picked(wrong)), None);
        }
    }

    #[test]
    fn codex_is_told_the_answers() {
        let event = question("PreToolUse", "request_user_input");
        assert!(read(&event, Agent::Codex).is_some());
        let out = output(&event, Answer::Picked(vec![vec![0], vec![1]]));
        assert_eq!(out["permissionDecision"], "deny");
        let reason = out["permissionDecisionReason"].as_str().unwrap();
        assert!(
            reason.contains("Which colour? Red\nWhich parts? Side"),
            "{reason}"
        );
    }

    #[test]
    fn a_permission_can_be_given_once_always_or_not() {
        let rule = json!({"type": "addRules", "behavior": "allow", "destination": "localSettings",
            "rules": [{"toolName": "Bash", "ruleContent": "npm test *"}, {"toolName": "Read"}]});
        let event = json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "npm test\n\u{202e}x"}, "permission_suggestions": [rule]});
        let ask = read(&event, Agent::Claude).unwrap();
        assert_eq!(
            ask,
            Ask::Permit {
                about: "Run a command".into(),
                text: "npm test\n\u{fffd}x".into(),
                always: Some("npm test *, every Read".into())
            }
        );
        assert_eq!(Ask::from_json(&ask.to_json()), Some(ask));
        assert_eq!(
            output(&event, Answer::Allow)["decision"],
            json!({"behavior": "allow"})
        );
        assert_eq!(output(&event, Answer::Deny)["decision"]["behavior"], "deny");
        assert_eq!(
            output(&event, Answer::Always)["decision"]["updatedPermissions"],
            json!([rule])
        );
        let Some(Ask::Permit { always: None, .. }) = read(&event, Agent::Codex) else {
            panic!("Codex refuses rules from a hook");
        };
    }

    #[test]
    fn a_plan_is_approved_with_its_input() {
        let event = json!({"hook_event_name": "PermissionRequest", "tool_name": "ExitPlanMode",
            "tool_input": {"plan": "1. Go", "planFilePath": "/p.md"}});
        let out = output(&event, Answer::Allow);
        assert_eq!(out["decision"]["updatedInput"], event["tool_input"]);
    }

    #[test]
    fn an_edit_shows_what_changes() {
        let input = json!({"file_path": "a.rs", "old_string": "x", "new_string": "y\nz"});
        assert_eq!(call("Edit", &input), "a.rs\n- x\n+ y\n+ z");
    }
}
