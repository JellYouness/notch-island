//! What an assistant wants an answer to, and the answer on its way back.
//!
//! The hook process keeps what the assistant sent and the island only sends back
//! which button was pressed, so the island can never change a command.

use crate::claude::{Agent, describe, short};
use serde_json::{Map, Value, json};

/// The most text the island is given to show. Its card has room for less.
const TEXT_MAX: usize = 1500;
/// The same for a message, which can be scrolled.
const MESSAGE_MAX: usize = 6000;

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
    /// It has finished and said this. What comes next is up to the person.
    Next(String),
}

/// The answer to one question: the numbers of the chosen options, and what the person
/// wrote themselves.
pub type Picked = (Vec<usize>, String);

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Allow,
    Always,
    Deny,
    /// One for each question.
    Picked(Vec<Picked>),
    /// Words in place of a yes or no, or the next message.
    Said(String),
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Shows characters that are invisible or turn text around, which could make a
/// command look like another one.
fn visible(s: &str, max: usize) -> String {
    let mut out: String = s
        .chars()
        .filter(|c| *c != '\r')
        .take(max)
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
    if s.chars().nth(max).is_some() {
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
        ("Bash" | "PowerShell", what) => short(&visible(what, TEXT_MAX), 80),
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
    (!names.is_empty()).then(|| (entry.clone(), visible(&names.join(", "), TEXT_MAX)))
}

fn questions(input: &Value) -> Option<Vec<Question>> {
    let all = input.get("questions")?.as_array()?;
    let mut out = Vec::new();
    for q in all {
        let options = q.get("options")?.as_array()?;
        let option = |o: &Value| (short(text(o, "label"), 80), short(text(o, "description"), 120));
        out.push(Question {
            text: visible(text(q, "question"), TEXT_MAX),
            options: options.iter().map(option).collect(),
            multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    // What does not fit on a card is answered where it was asked.
    let fits = (1..=4).contains(&out.len()) && out.iter().all(|q| (1..=4).contains(&q.options.len()));
    fits.then_some(out)
}

/// A message without the signs that only format it.
fn plain(message: &str) -> String {
    let mut out = String::new();
    for line in message
        .trim()
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
    {
        let start = line.trim_start();
        let indent = &line[..line.len() - start.len()];
        let text = start.trim_start_matches('#');
        let text = if text.starts_with(' ') {
            text.trim_start()
        } else {
            start
        };
        let bullet = text.strip_prefix("- ").or(text.strip_prefix("* "));
        out.push_str(indent);
        if let Some(item) = bullet {
            out.push_str("• ");
            out.push_str(item);
        } else {
            out.push_str(text);
        }
        out.push('\n');
    }
    out.replace("**", "").replace('`', "").trim_end().into()
}

/// What a hook's input asks, if the island can answer it.
pub fn read(event: &Value, agent: Agent) -> Option<Ask> {
    let (tool, null) = (text(event, "tool_name"), Value::Null);
    let input = event.get("tool_input").unwrap_or(&null);
    match (text(event, "hook_event_name"), tool) {
        // Codex is not asked, because its hook does not say whether anybody is there.
        ("Stop", _) if agent == Agent::Claude => {
            let message = plain(text(event, "last_assistant_message"));
            (!message.is_empty()).then(|| Ask::Next(visible(&message, MESSAGE_MAX)))
        }
        ("PermissionRequest", "AskUserQuestion") | ("PreToolUse", "request_user_input") => {
            questions(input).map(Ask::Questions)
        }
        ("PermissionRequest", _) => Some(Ask::Permit {
            about: about(tool, input),
            text: visible(&call(tool, input), TEXT_MAX),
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
    if name == "Stop" {
        // Claude goes on with the reason that it should not stop.
        let Answer::Said(said) = answer else { return None };
        let reason = format!("The user read your message in Jazeera Notch and replied:\n\n{said}");
        return Some(json!({"decision": "block", "reason": reason}).to_string());
    }
    let out = match (answer, tool) {
        (Answer::Picked(picked), _) => {
            let asked = input.get("questions")?.as_array()?;
            if asked.len() != picked.len() {
                return None;
            }
            let mut answers = Map::new();
            for (q, (picked, said)) in asked.iter().zip(picked) {
                let options = q.get("options")?.as_array()?;
                let labels: Option<Vec<&str>> = picked
                    .iter()
                    .map(|i| options.get(*i).map(|o| text(o, "label")))
                    .collect();
                let mut labels = labels?;
                labels.extend((!said.is_empty()).then_some(said.as_str()));
                answers.insert(text(q, "question").into(), json!(labels.join(", ")));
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
        (Answer::Said(said), _) => json!({"decision": {
            "behavior": "deny",
            "message": format!("The user did not approve this and wrote instead:\n\n{said}"),
        }}),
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
            Answer::Said(said) => json!({"said": said}),
        }
        .to_string()
    }

    pub fn decode(s: &str) -> Option<Self> {
        match serde_json::from_str(s).ok()? {
            Value::String(s) if s == "allow" => Some(Answer::Allow),
            Value::String(s) if s == "always" => Some(Answer::Always),
            Value::String(s) if s == "deny" => Some(Answer::Deny),
            Value::Array(all) => {
                let one = |v: &Value| -> Option<Picked> {
                    let numbers = v.get(0)?.as_array()?.iter();
                    let numbers = numbers.map(|n| n.as_u64().map(|n| n as usize));
                    Some((numbers.collect::<Option<_>>()?, v.get(1)?.as_str()?.into()))
                };
                all.iter().map(one).collect::<Option<_>>().map(Answer::Picked)
            }
            Value::Object(o) => Some(Answer::Said(o.get("said")?.as_str()?.into())),
            _ => None,
        }
    }
}

impl Ask {
    pub fn to_json(&self) -> Value {
        match self {
            Ask::Permit { about, text, always } => json!([about, text, always]),
            Ask::Next(message) => json!(message),
            Ask::Questions(all) => {
                let one = |q: &Question| json!([q.text, q.options, q.multi]);
                json!({"q": all.iter().map(one).collect::<Vec<_>>()})
            }
        }
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        if let Some(message) = v.as_str() {
            return Some(Ask::Next(message.into()));
        }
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
        let out = output(
            &event,
            Answer::Picked(vec![(vec![1], "".into()), (vec![0, 2], "my own".into())]),
        );
        let input = &out["decision"]["updatedInput"];
        assert_eq!(input["questions"], event["tool_input"]["questions"]);
        assert_eq!(
            input["answers"],
            json!({"Which colour?": "Blue", "Which parts?": "Top, Back, my own"})
        );
        for wrong in [vec![vec![1]], vec![vec![7], vec![0]]] {
            let wrong = wrong.into_iter().map(|p| (p, String::new())).collect();
            assert_eq!(decision(&event, &Answer::Picked(wrong)), None);
        }
    }

    #[test]
    fn codex_is_told_the_answers() {
        let event = question("PreToolUse", "request_user_input");
        assert!(read(&event, Agent::Codex).is_some());
        let out = output(
            &event,
            Answer::Picked(vec![(vec![0], "".into()), (vec![1], "".into())]),
        );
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
    fn words_can_take_the_place_of_a_button() {
        let said = || Answer::Said("Use \"yarn\"\nplease".into());
        let event = json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "npm test"}});
        let out = output(&event, said());
        assert_eq!(out["decision"]["behavior"], "deny", "words never allow anything");
        assert!(
            out["decision"]["message"]
                .as_str()
                .unwrap()
                .ends_with("Use \"yarn\"\nplease")
        );

        let event = json!({"hook_event_name": "Stop",
            "last_assistant_message": "## Done\n\n- **Both** `a.rs`\n```sh\nls #x\n```\nShall I push?"});
        let ask = read(&event, Agent::Claude).unwrap();
        assert_eq!(ask, Ask::Next("Done\n\n• Both a.rs\nls #x\nShall I push?".into()));
        assert_eq!(Ask::from_json(&ask.to_json()), Some(ask));
        assert_eq!(read(&event, Agent::Codex), None);
        let v: Value = serde_json::from_str(&decision(&event, &said()).unwrap()).unwrap();
        assert_eq!(v["decision"], "block");
        assert!(v["reason"].as_str().unwrap().ends_with("please"));
        assert_eq!(decision(&event, &Answer::Allow), None);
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
