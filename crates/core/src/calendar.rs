//! Finds the next meetings in an iCalendar feed (RFC 5545), the format behind the
//! private links that Google Calendar, Outlook and iCloud offer.
//!
//! Local times are kept as seconds since 1970 "as if they were UTC", and only
//! turned into real time through the feed's own VTIMEZONE rules.

use serde_json::{Value, json};

const DAY: i64 = 86_400;
/// Events kept of one calendar, which bounds the memory it can take.
const MOST: usize = 100;

/// How many calendars there can be, which is also how many colours there are.
pub const CALENDARS: usize = 6;

/// One of the person's calendars.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calendar {
    pub id: u64,
    pub name: String,
    /// Gives read access, so it is a secret.
    pub link: String,
    /// The number of its colour.
    pub color: usize,
    pub hidden: bool,
    /// The last try to read it failed.
    pub stale: bool,
}

/// What a calendar's link returned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    /// Empty if the calendar does not say.
    pub name: String,
    pub meetings: Vec<Meeting>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meeting {
    /// Unix time in milliseconds.
    pub start: u64,
    pub end: u64,
    pub title: String,
    /// Where to join, if the event has a link to a known meeting service.
    pub link: Option<String>,
    /// It has no time of day.
    pub all_day: bool,
    /// This computer's offset from UTC when it starts, in minutes.
    pub offset: i64,
    /// The calendar it comes from.
    pub calendar: u64,
}

impl Meeting {
    /// The day it starts on here, in days since 1970-01-01.
    pub fn day(&self) -> i64 {
        (self.start as i64 / 60_000 + self.offset).div_euclid(1440)
    }
}

/// A day as "Mon 28".
pub fn day_name(day: i64) -> String {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    format!("{} {}", NAMES[weekday(day) as usize], civil(day).2)
}

/// What to call a calendar that does not say its name.
pub fn name_of(link: &str) -> &'static str {
    let host = link.split('/').nth(2).unwrap_or_default();
    let known = [
        ("google.com", "Google"),
        ("office365.com", "Outlook"),
        ("office.com", "Outlook"),
        ("outlook.com", "Outlook"),
        ("live.com", "Outlook"),
        ("icloud.com", "iCloud"),
    ];
    let name = known.iter().find(|(end, _)| host.ends_with(end));
    name.map_or("Calendar", |k| k.1)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<usize>,
    until: Option<Time>,
    months: Vec<i64>,
    month_days: Vec<i64>,
    /// (which one in the month, or 0 for all; weekday with Monday as 0)
    days: Vec<(i64, i64)>,
    positions: Vec<i64>,
    week_start: i64,
}

#[derive(Clone, Debug, PartialEq)]
enum ZoneRef {
    Utc,
    Floating,
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Time {
    local: i64,
    zone: ZoneRef,
    date_only: bool,
}

#[derive(Default, Clone, Debug)]
struct Entry {
    uid: String,
    start: Option<Time>,
    end: Option<Time>,
    duration: Option<i64>,
    title: String,
    link: Option<String>,
    cancelled: bool,
    rule: Option<Rule>,
    skipped: Vec<Time>,
    added: Vec<Time>,
    replaces: Option<Time>,
}

#[derive(Default, Debug)]
struct Observance {
    start: i64,
    from: i64,
    to: i64,
    rule: Option<Rule>,
}

#[derive(Default, Debug)]
struct Zone {
    name: String,
    observances: Vec<Observance>,
}

/// Days since 1970-01-01 (Howard Hinnant's civil calendar algorithm).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(m <= 2),
        m,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

fn month_length(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days(ny, nm, 1) - days(y, m, 1)
}

/// Monday is 0.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

fn number(s: &str) -> Option<i64> {
    s.parse().ok()
}

fn parse_time(value: &str, tzid: Option<&str>) -> Option<Time> {
    if !value.is_ascii() || value.len() < 8 {
        return None;
    }
    let date = days(number(&value[..4])?, number(&value[4..6])?, number(&value[6..8])?);
    let date_only = value.len() < 15;
    let mut local = date * DAY;
    if !date_only {
        local += number(&value[9..11])? * 3600 + number(&value[11..13])? * 60 + number(&value[13..15])?;
    }
    let zone = match tzid {
        _ if value.ends_with('Z') => ZoneRef::Utc,
        Some(name) => ZoneRef::Named(name.into()),
        None => ZoneRef::Floating,
    };
    Some(Time {
        local,
        zone,
        date_only,
    })
}

fn parse_duration(s: &str) -> Option<i64> {
    let (mut total, mut n) = (0, 0);
    for c in s.trim_start_matches(['+', 'P']).chars() {
        match c {
            '0'..='9' => n = n * 10 + c as i64 - 48,
            'T' => {}
            _ => {
                total += n * match c {
                    'W' => 7 * DAY,
                    'D' => DAY,
                    'H' => 3600,
                    'M' => 60,
                    'S' => 1,
                    _ => return None,
                };
                n = 0;
            }
        }
    }
    Some(total)
}

fn parse_offset(s: &str) -> Option<i64> {
    let sign = if s.starts_with('-') { -1 } else { 1 };
    let digits = s.trim_start_matches(['+', '-']);
    if !digits.is_ascii() || digits.len() < 4 {
        return None;
    }
    let seconds = digits.get(4..6).and_then(number).unwrap_or(0);
    Some(sign * (number(&digits[..2])? * 3600 + number(&digits[2..4])? * 60 + seconds))
}

fn parse_weekday(s: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|d| *d == s)
        .map(|i| i as i64)
}

fn parse_rule(s: &str) -> Option<Rule> {
    let mut rule = Rule {
        freq: Freq::Daily,
        interval: 1,
        count: None,
        until: None,
        months: vec![],
        month_days: vec![],
        days: vec![],
        positions: vec![],
        week_start: 0,
    };
    let mut known = false;
    for part in s.split(';') {
        let (key, value) = part.split_once('=')?;
        let numbers = || value.split(',').filter_map(number).collect::<Vec<_>>();
        match key {
            "FREQ" => {
                rule.freq = match value {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                };
                known = true;
            }
            "INTERVAL" => rule.interval = number(value)?.max(1),
            "COUNT" => rule.count = value.parse().ok(),
            "UNTIL" => rule.until = parse_time(value, None),
            "BYMONTH" => rule.months = numbers(),
            "BYMONTHDAY" => rule.month_days = numbers(),
            "BYSETPOS" => rule.positions = numbers(),
            "WKST" => rule.week_start = parse_weekday(value)?,
            "BYDAY" => {
                for day in value.split(',') {
                    let split = day.len().checked_sub(2).filter(|i| day.is_char_boundary(*i))?;
                    let (nth, name) = day.split_at(split);
                    let nth = if nth.is_empty() {
                        0
                    } else {
                        number(nth.trim_start_matches('+'))?
                    };
                    rule.days.push((nth, parse_weekday(name)?));
                }
            }
            _ => {}
        }
    }
    known.then_some(rule)
}

impl Rule {
    /// The days this rule picks in one month.
    fn in_month(&self, y: i64, m: i64, default_day: i64) -> Vec<i64> {
        let (first, length) = (days(y, m, 1), month_length(y, m));
        let on_weekday = |d: i64| {
            self.days.iter().any(|(nth, w)| {
                weekday(first + d - 1) == *w
                    && match nth {
                        0 => true,
                        n if *n > 0 => (d - 1) / 7 + 1 == *n,
                        n => (length - d) / 7 + 1 == -n,
                    }
            })
        };
        let on_date = |d: i64| self.month_days.iter().any(|n| *n == d || length + 1 + n == d);
        (1..=length)
            .filter(|d| match (self.days.is_empty(), self.month_days.is_empty()) {
                (true, true) => *d == default_day,
                (false, true) => on_weekday(*d),
                (true, false) => on_date(*d),
                (false, false) => on_weekday(*d) && on_date(*d),
            })
            .map(|d| first + d - 1)
            .collect()
    }

    /// Local start times in `from..=to` for an event first held at `start`.
    fn expand(&self, start: i64, until: Option<i64>, from: i64, to: i64) -> Vec<i64> {
        let (day0, time) = (start.div_euclid(DAY), start.rem_euclid(DAY));
        let (y0, m0, d0) = civil(day0);
        let last = until.map_or(to, |u| u.min(to));
        let mut out = Vec::new();
        let mut seen = 0;
        // Without a count, periods that end well before `from` can be skipped.
        let length = match self.freq {
            Freq::Daily => 1,
            Freq::Weekly => 7,
            Freq::Monthly => 31,
            Freq::Yearly => 366,
        } * self.interval;
        let skip = (from.div_euclid(DAY) - day0) / length - 2;
        let first = if self.count.is_none() { skip.max(0) } else { 0 };
        for k in first..first + 50_000 {
            let step = k * self.interval;
            let (opens, mut picked) = match self.freq {
                Freq::Daily => {
                    let day = day0 + step;
                    let (y, m, _) = civil(day);
                    let fits = self.in_month(y, m, civil(day).2).contains(&day);
                    (day, if fits { vec![day] } else { vec![] })
                }
                Freq::Weekly => {
                    let week = day0 - (weekday(day0) - self.week_start).rem_euclid(7) + step * 7;
                    let wanted = |d: &i64| match self.days.is_empty() {
                        true => weekday(*d) == weekday(day0),
                        false => self.days.iter().any(|(_, w)| *w == weekday(*d)),
                    };
                    (week, (week..week + 7).filter(wanted).collect())
                }
                Freq::Monthly => {
                    let months = y0 * 12 + m0 - 1 + step;
                    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
                    (days(y, m, 1), self.in_month(y, m, d0))
                }
                Freq::Yearly => {
                    let own = [m0];
                    let months = if self.months.is_empty() {
                        &own[..]
                    } else {
                        &self.months
                    };
                    let in_range = months.iter().filter(|m| (1..=12).contains(*m));
                    let mut all: Vec<_> = in_range.flat_map(|m| self.in_month(y0 + step, *m, d0)).collect();
                    all.sort_unstable();
                    (days(y0 + step, 1, 1), all)
                }
            };
            if opens * DAY > last {
                break;
            }
            if !self.months.is_empty() {
                picked.retain(|d| self.months.contains(&civil(*d).1));
            }
            if !self.positions.is_empty() {
                let n = picked.len() as i64;
                let chosen = |i: i64| self.positions.iter().any(|p| *p == i + 1 || n + p == i);
                picked = (0..n)
                    .filter(|i| chosen(*i))
                    .map(|i| picked[i as usize])
                    .collect();
            }
            for day in picked {
                let at = day * DAY + time;
                if at < start {
                    continue;
                }
                seen += 1;
                if at > last || self.count.is_some_and(|c| seen > c) {
                    return out;
                }
                if at >= from {
                    out.push(at);
                }
            }
        }
        out
    }
}

impl Zone {
    /// The offset from UTC in force at a local time.
    fn offset(&self, local: i64) -> Option<i64> {
        let latest = |o: &Observance| match &o.rule {
            _ if o.start > local => None,
            Some(rule) => {
                let until = rule.until.as_ref().map(|u| match u.zone {
                    ZoneRef::Utc => u.local + o.from,
                    _ => u.local,
                });
                let recent = rule.expand(o.start, until, local - 400 * DAY, local);
                // A rule that ended long ago still marks when it last applied.
                recent
                    .last()
                    .copied()
                    .or(until.filter(|u| *u < local))
                    .or(Some(o.start))
            }
            None => Some(o.start),
        };
        self.observances
            .iter()
            .filter_map(|o| latest(o).map(|at| (at, o.to)))
            .max()
            .map(|(_, to)| to)
            .or_else(|| self.observances.iter().min_by_key(|o| o.start).map(|o| o.from))
    }
}

/// This computer's offset from UTC at a Unix time, both in seconds.
pub type Here<'a> = &'a dyn Fn(i64) -> i64;

struct Zones<'a> {
    zones: Vec<Zone>,
    /// For times without a zone.
    here: Here<'a>,
}

impl Zones<'_> {
    fn offset_here(&self, local: i64) -> i64 {
        (self.here)(local - (self.here)(local))
    }

    fn offset(&self, zone: &ZoneRef, local: i64) -> i64 {
        match zone {
            ZoneRef::Utc => 0,
            ZoneRef::Floating => self.offset_here(local),
            ZoneRef::Named(name) => {
                let zone = self.zones.iter().find(|z| z.name == *name);
                zone.and_then(|z| z.offset(local))
                    .unwrap_or_else(|| self.offset_here(local))
            }
        }
    }

    fn utc(&self, t: &Time) -> i64 {
        t.local - self.offset(&t.zone, t.local)
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

/// The first link to a known meeting service. Only these are ever opened.
pub fn meeting_link(text: &str) -> Option<String> {
    const SERVICES: [&str; 10] = [
        "meet.google.com",
        "zoom.us",
        "zoom.com",
        "zoomgov.com",
        "teams.microsoft.com",
        "teams.live.com",
        "teams.cloud.microsoft",
        "webex.com",
        "whereby.com",
        "meet.jit.si",
    ];
    text.match_indices("https://").find_map(|(i, _)| {
        let end = |c: char| c.is_whitespace() || c.is_control() || "<>\"')]\\".contains(c);
        let url = text[i..].split(end).next()?.trim_end_matches(['.', ',', ';']);
        let host = url[8..].split(['/', '?', '#']).next()?.to_ascii_lowercase();
        let known = SERVICES.iter().any(|s| {
            host.strip_suffix(s)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        });
        // "user@host" and "host:port" never match, because the host must end in a service.
        (known && !host.contains('@') && url[8..].contains('/')).then(|| url.to_string())
    })
}

/// Splits "NAME;PARAM=x:value" and picks out the TZID parameter.
fn split_line(line: &str) -> Option<(&str, Option<&str>, &str)> {
    let mut quoted = false;
    let colon = line.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut params = head.split(';');
    let name = params.next()?;
    let tzid = params
        .find_map(|p| p.strip_prefix("TZID="))
        .map(|t| t.trim_matches('"'));
    Some((name, tzid, value))
}

#[derive(Default)]
struct Reader {
    inside: Vec<String>,
    entry: Entry,
    entries: Vec<Entry>,
    zones: Vec<Zone>,
    name: String,
    /// Events that ended before this local time are not kept.
    cutoff: i64,
}

impl Reader {
    fn line(&mut self, line: &str) {
        let Some((name, tzid, value)) = split_line(line) else {
            return;
        };
        match name {
            "BEGIN" => {
                match value {
                    "VEVENT" => self.entry = Entry::default(),
                    "VTIMEZONE" => self.zones.push(Zone::default()),
                    "STANDARD" | "DAYLIGHT" => {
                        if let Some(zone) = self.zones.last_mut() {
                            zone.observances.push(Observance::default());
                        }
                    }
                    _ => {}
                }
                self.inside.push(value.into());
            }
            "END" => {
                self.inside.pop();
                if value == "VEVENT" {
                    let entry = std::mem::take(&mut self.entry);
                    // Replacements stay, because they cancel the original date.
                    let kept = entry.rule.is_some() || entry.replaces.is_some() || !entry.added.is_empty();
                    let recent = |t: &Time| t.local > self.cutoff;
                    if kept || entry.end.as_ref().or(entry.start.as_ref()).is_some_and(recent) {
                        self.entries.push(entry);
                    }
                }
            }
            _ => match self.inside.last().map(String::as_str) {
                Some("VEVENT") => self.event_line(name, tzid, value),
                Some("VCALENDAR") if name == "X-WR-CALNAME" => {
                    let words = unescape(value).split_whitespace().collect::<Vec<_>>().join(" ");
                    self.name = words.chars().take(60).collect();
                }
                Some("VTIMEZONE") if name == "TZID" => {
                    if let Some(zone) = self.zones.last_mut() {
                        zone.name = value.into();
                    }
                }
                Some("STANDARD" | "DAYLIGHT") => {
                    let zone = self.zones.last_mut();
                    let Some(o) = zone.and_then(|z| z.observances.last_mut()) else {
                        return;
                    };
                    match name {
                        "DTSTART" => o.start = parse_time(value, None).map_or(0, |t| t.local),
                        "TZOFFSETFROM" => o.from = parse_offset(value).unwrap_or(0),
                        "TZOFFSETTO" => o.to = parse_offset(value).unwrap_or(0),
                        "RRULE" => o.rule = parse_rule(value),
                        _ => {}
                    }
                }
                _ => {}
            },
        }
    }

    fn event_line(&mut self, name: &str, tzid: Option<&str>, value: &str) {
        let e = &mut self.entry;
        let times = || value.split(',').filter_map(|v| parse_time(v, tzid));
        match name {
            "UID" => e.uid = value.into(),
            "DTSTART" => e.start = parse_time(value, tzid),
            "DTEND" => e.end = parse_time(value, tzid),
            "DURATION" => e.duration = parse_duration(value),
            "SUMMARY" => e.title = unescape(value).split_whitespace().collect::<Vec<_>>().join(" "),
            "STATUS" => e.cancelled = value == "CANCELLED",
            "RRULE" => e.rule = parse_rule(value),
            "EXDATE" => e.skipped.extend(times()),
            "RDATE" => e.added.extend(times()),
            "RECURRENCE-ID" => e.replaces = parse_time(value, tzid),
            // The dedicated fields are more reliable than links found in a description.
            "X-GOOGLE-CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "URL" => {
                e.link = meeting_link(&unescape(value)).or(e.link.take());
            }
            "LOCATION" | "DESCRIPTION" if e.link.is_none() => e.link = meeting_link(&unescape(value)),
            _ => {}
        }
    }
}

/// Events that end after `now` and start within `ahead` seconds, soonest first.
/// `now` is Unix time in seconds.
pub fn upcoming(feed: &str, now: i64, here: Here, ahead: i64) -> Result<Feed, String> {
    if !feed
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("BEGIN:VCALENDAR")
    {
        return Err("that link did not return a calendar".into());
    }
    let mut reader = Reader {
        cutoff: now - 2 * DAY,
        ..Default::default()
    };
    let mut line = String::new();
    for raw in feed.lines() {
        // A line that starts with a space continues the one before.
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            line.push_str(rest);
        } else {
            reader.line(&line);
            line.clear();
            line.push_str(raw);
        }
    }
    reader.line(&line);

    let zones = Zones {
        zones: reader.zones,
        here,
    };
    let entries = reader.entries;
    let mut out = Vec::new();
    for e in &entries {
        let Some(start) = e.start.as_ref().filter(|_| !e.cancelled) else {
            continue;
        };
        let first = zones.utc(start);
        let length = match (&e.end, e.duration) {
            (Some(end), _) => zones.utc(end) - first,
            (None, Some(d)) => d,
            _ if start.date_only => DAY,
            _ => 0,
        }
        .max(0);
        let mut starts = vec![first];
        if let Some(rule) = &e.rule {
            let until = rule.until.as_ref().map(|u| match u.zone {
                ZoneRef::Utc => u.local + zones.offset(&start.zone, u.local),
                _ if u.date_only => u.local + DAY - 1,
                _ => u.local,
            });
            // A day of slack on both sides covers every offset.
            let dates = rule.expand(start.local, until, now - length - DAY, now + ahead + DAY);
            let real = |local| {
                zones.utc(&Time {
                    local,
                    ..start.clone()
                })
            };
            starts = dates.into_iter().map(real).collect();
        }
        starts.extend(
            e.added
                .iter()
                .filter(|t| t.date_only == start.date_only)
                .map(|t| zones.utc(t)),
        );
        let skipped: Vec<i64> = e.skipped.iter().map(|t| zones.utc(t)).collect();
        for at in starts {
            let replaced = || {
                e.replaces.is_none()
                    && entries
                        .iter()
                        .any(|o| o.uid == e.uid && o.replaces.as_ref().is_some_and(|r| zones.utc(r) == at))
            };
            if at + length > now && at <= now + ahead && !skipped.contains(&at) && !replaced() {
                out.push(Meeting {
                    start: at as u64 * 1000,
                    end: (at + length) as u64 * 1000,
                    title: if e.title.is_empty() {
                        "Busy".into()
                    } else {
                        e.title.clone()
                    },
                    link: e.link.clone(),
                    all_day: start.date_only,
                    offset: here(at) / 60,
                    calendar: 0,
                });
            }
        }
    }
    out.sort_by(|a, b| (a.start, &a.title).cmp(&(b.start, &b.title)));
    out.dedup();
    out.truncate(MOST);
    Ok(Feed {
        name: reader.name,
        meetings: out,
    })
}

/// What came of downloading a calendar, by its id.
pub type Fetched = (u64, Result<Feed, String>);

/// The form passed from the short-lived calendar process to the island.
pub fn encode(all: &[Fetched]) -> String {
    let meeting = |m: &Meeting| json!([m.start, m.end, m.title, m.link, m.all_day, m.offset]);
    let one = |(id, result): &Fetched| match result {
        Ok(f) => json!([id, f.name, f.meetings.iter().map(meeting).collect::<Vec<_>>()]),
        Err(reason) => json!([id, reason]),
    };
    Value::from(all.iter().map(one).collect::<Vec<_>>()).to_string()
}

pub fn decode(s: &str) -> Option<Vec<Fetched>> {
    let v: Value = serde_json::from_str(s).ok()?;
    let one = |v: &Value| {
        let id = v.get(0)?.as_u64()?;
        let text = v.get(1)?.as_str()?.to_string();
        let Some(list) = v.get(2) else {
            return Some((id, Err(text)));
        };
        let meeting = |m: &Value| {
            Some(Meeting {
                start: m.get(0)?.as_u64()?,
                end: m.get(1)?.as_u64()?,
                title: m.get(2)?.as_str()?.into(),
                link: m.get(3)?.as_str().map(String::from),
                all_day: m.get(4)?.as_bool()?,
                offset: m.get(5)?.as_i64()?,
                calendar: id,
            })
        };
        let meetings = list.as_array()?.iter().map(meeting).collect::<Option<_>>()?;
        Some((id, Ok(Feed { name: text, meetings })))
    };
    v.as_array()?.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARIS: &str = "BEGIN:VTIMEZONE\r\nTZID:Europe/Paris\r\n\
        BEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\n\
        BEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n";

    fn utc(s: &str) -> i64 {
        parse_time(s, None).unwrap().local
    }

    fn feed(events: &[&str]) -> String {
        let events: String = events
            .iter()
            .map(|e| format!("BEGIN:VEVENT\r\n{e}\r\nEND:VEVENT\r\n"))
            .collect();
        format!("BEGIN:VCALENDAR\r\n{PARIS}{events}END:VCALENDAR\r\n")
    }

    /// Start times found in the day after `now`, as UTC.
    fn starts(events: &[&str], now: &str, ahead_days: i64) -> Vec<i64> {
        let found = upcoming(&feed(events), utc(now), &|_| 0, ahead_days * DAY).unwrap();
        found.meetings.iter().map(|m| m.start as i64 / 1000).collect()
    }

    #[test]
    fn dates_round_trip() {
        for d in [-719_468, -1, 0, 59, 11_016, 20_812] {
            let (y, m, dd) = civil(d);
            assert_eq!(days(y, m, dd), d);
        }
        assert_eq!(civil(days(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(weekday(days(2026, 12, 25)), 4, "a Friday");
    }

    #[test]
    fn a_weekly_meeting_follows_daylight_saving() {
        let e = "UID:1\r\nSUMMARY:Standup\r\nDTSTART;TZID=Europe/Paris:20260105T093000\r\nDTEND;TZID=Europe/Paris:20260105T100000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE";
        assert_eq!(
            starts(&[e], "20260323T000000Z", 3),
            [utc("20260323T083000Z"), utc("20260325T083000Z")]
        );
        assert_eq!(starts(&[e], "20260330T000000Z", 1), [utc("20260330T073000Z")]);
    }

    #[test]
    fn exceptions_moves_and_cancellations_apply() {
        let base = "UID:1\r\nDTSTART;TZID=Europe/Paris:20261201T100000\r\nDURATION:PT30M\r\nRRULE:FREQ=DAILY\r\nEXDATE;TZID=Europe/Paris:20261224T100000";
        let moved = "UID:1\r\nRECURRENCE-ID;TZID=Europe/Paris:20261225T100000\r\nDTSTART;TZID=Europe/Paris:20261225T160000\r\nDURATION:PT30M";
        let cancelled = "UID:1\r\nSTATUS:CANCELLED\r\nRECURRENCE-ID;TZID=Europe/Paris:20261226T100000\r\nDTSTART;TZID=Europe/Paris:20261226T100000";
        let found = starts(&[base, moved, cancelled], "20261224T000000Z", 3);
        assert_eq!(found, [utc("20261225T150000Z")]);
    }

    #[test]
    fn rules_cover_the_common_patterns() {
        let find = |rule: &str, start: &str, from: &str, to: &str| {
            let rule = parse_rule(rule).unwrap();
            let until = rule.until.as_ref().map(|u| u.local);
            rule.expand(utc(start), until, utc(from), utc(to))
        };
        let last_friday = "FREQ=MONTHLY;BYDAY=-1FR";
        assert_eq!(
            find(
                last_friday,
                "20260130T090000",
                "20261201T000000",
                "20261231T000000"
            ),
            [utc("20261225T090000")]
        );
        let last_workday = "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1";
        assert_eq!(
            find(
                last_workday,
                "20260130T090000",
                "20261001T000000",
                "20261031T230000"
            ),
            [utc("20261030T090000")]
        );
        let fortnight = "FREQ=WEEKLY;INTERVAL=2";
        assert_eq!(
            find(fortnight, "20261201T090000", "20261202T000000", "20261230T000000"),
            [utc("20261215T090000"), utc("20261229T090000")]
        );
        assert_eq!(
            find(
                "FREQ=DAILY;COUNT=3",
                "20261201T090000",
                "20261203T000000",
                "20261230T000000"
            ),
            [utc("20261203T090000")]
        );
        assert!(
            find(
                "FREQ=DAILY;UNTIL=20261210T000000",
                "20261201T090000",
                "20261211T000000",
                "20261230T000000"
            )
            .is_empty()
        );
        assert_eq!(
            find(
                "FREQ=MONTHLY",
                "20260131T090000",
                "20260201T000000",
                "20260401T000000"
            ),
            [utc("20260331T090000")]
        );
        assert_eq!(
            find(
                "FREQ=YEARLY",
                "20201225T090000",
                "20260101T000000",
                "20261231T000000"
            ),
            [utc("20261225T090000")]
        );
    }

    #[test]
    fn a_running_meeting_is_kept() {
        let running = "UID:1\r\nDTSTART:20261225T120000Z\r\nDTEND:20261225T130000Z";
        assert_eq!(
            starts(&[running], "20261225T123000Z", 1),
            [utc("20261225T120000Z")]
        );
        assert!(starts(&[running], "20261225T130000Z", 1).is_empty());
    }

    #[test]
    fn a_day_lasts_from_midnight_to_midnight_here() {
        // The clock goes forward by an hour in the night to the 29th.
        let here = |at: i64| if at < utc("20260329T010000Z") { 3600 } else { 7200 };
        let days = "UID:1\r\nDTSTART;VALUE=DATE:20260328\r\nRRULE:FREQ=DAILY;COUNT=3";
        let call = "UID:2\r\nDTSTART:20260330T090000\r\nDURATION:PT1H";
        let found = upcoming(&feed(&[days, call]), utc("20260328T120000Z"), &here, 7 * DAY).unwrap();
        let found: Vec<_> = found
            .meetings
            .iter()
            .map(|m| (m.start / 1000, m.day(), m.all_day))
            .collect();
        let first = days_of("20260328");
        assert_eq!(
            found,
            [
                (utc("20260327T230000Z") as u64, first, true),
                (utc("20260328T230000Z") as u64, first + 1, true),
                (utc("20260329T220000Z") as u64, first + 2, true),
                (utc("20260330T070000Z") as u64, first + 2, false),
            ]
        );
        assert_eq!(day_name(first), "Sat 28");
    }

    fn days_of(date: &str) -> i64 {
        parse_time(date, None).unwrap().local / DAY
    }

    #[test]
    fn a_calendar_says_its_name() {
        let named = feed(&[]).replacen("\r\n", "\r\nX-WR-CALNAME:Work\\, team\r\n", 1);
        assert_eq!(upcoming(&named, 0, &|_| 0, DAY).unwrap().name, "Work, team");
        assert_eq!(
            name_of("https://calendar.google.com/calendar/ical/a/basic.ics"),
            "Google"
        );
        assert_eq!(
            name_of("https://outlook.office365.com/owa/calendar/a/calendar.ics"),
            "Outlook"
        );
        assert_eq!(name_of("https://example.com/google.com"), "Calendar");
    }

    #[test]
    fn titles_and_links_survive_folding_and_alarms() {
        let e = "UID:1\r\nDTSTART:20261225T120000Z\r\nSUMMARY:Plan\\, re\r\n view\r\nDESCRIPTION:Notes https://example.com/a\\nJoin: https://us02web.zoom.us/j/1\r\n 23?pwd=x\\nBye\r\nBEGIN:VALARM\r\nDESCRIPTION:Reminder\r\nSUMMARY:Alarm\r\nEND:VALARM";
        let found = upcoming(&feed(&[e]), utc("20261225T110000Z"), &|_| 0, DAY).unwrap();
        assert_eq!(found.meetings[0].title, "Plan, review");
        assert_eq!(
            found.meetings[0].link.as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x")
        );
        let all = vec![(0, Ok(found)), (7, Err("gone".into()))];
        assert_eq!(decode(&encode(&all)), Some(all));
    }

    #[test]
    fn only_known_hosts_are_offered() {
        for bad in [
            "https://evilzoom.us/j/1",
            "https://zoom.us.evil.com/j",
            "http://zoom.us/j/1",
            "https://zoom.us@evil.com/x",
            "https://evil.com/?u=https:/zoom.us/",
        ] {
            assert_eq!(meeting_link(bad), None, "{bad}");
        }
        assert!(meeting_link("<https://meet.google.com/abc-defg-hij>").is_some());
    }

    #[test]
    fn a_web_page_is_not_a_calendar() {
        assert!(upcoming("<!DOCTYPE html>", 0, &|_| 0, DAY).is_err());
    }
}
