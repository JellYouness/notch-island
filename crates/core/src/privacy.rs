//! The names of the programs that use the microphone or camera, as people know them.

/// Windows lists a program by its path with "#" in place of each backslash, or by
/// the name of its package.
pub fn program(key: &str) -> String {
    let name = match key.rsplit_once('#') {
        Some((_, file)) => file,
        // Publisher.Name_1a2b3c, of which only the name says something.
        None => key
            .split('_')
            .next()
            .and_then(|p| p.rsplit('.').next())
            .unwrap_or(key),
    };
    let lower = name.to_ascii_lowercase();
    let name = name
        .get(..name.len().saturating_sub(4))
        .filter(|_| lower.ends_with(".exe"))
        .unwrap_or(name);
    if lower.contains("whatsapp") {
        return "WhatsApp".into();
    }
    match lower.trim_end_matches(".exe") {
        "ciscocollabhost" | "webexhost" => return "Webex".into(),
        "yourphone" | "phoneexperiencehost" => return "Phone Link".into(),
        "msteams" | "ms-teams" => return "Teams".into(),
        "msedge" | "msedgewebview2" => return "Edge".into(),
        "obs64" | "obs32" => return "OBS".into(),
        _ => {}
    }
    let mut words = String::new();
    for c in name.chars() {
        if c.is_uppercase() && words.ends_with(char::is_lowercase) {
            words.push(' ');
        }
        // Many file names are all in lower case.
        if words.is_empty() {
            words.extend(c.to_uppercase());
        } else {
            words.push(c);
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_have_readable_names() {
        for (key, name) in [
            ("C:#Program Files#Google#Chrome#Application#chrome.exe", "Chrome"),
            ("C:#Users#a#AppData#Roaming#Zoom#bin#Zoom.EXE", "Zoom"),
            ("MSTeams_8wekyb3d8bbwe", "Teams"),
            ("Microsoft.WindowsCamera_8wekyb3d8bbwe", "Windows Camera"),
            ("5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "WhatsApp"),
            ("C:#élan", "Élan"),
            ("", ""),
        ] {
            assert_eq!(program(key), name);
        }
    }
}
