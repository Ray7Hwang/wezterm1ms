//! OSC 7501 program status: a program tells the terminal whether it is idle,
//! working, blocked on the user, done or failed.
//!
//! Spec: <https://www.superlogical.com/rex/docs/build/program-status> (revision 0.4).
//! Claude Code, pi and agy (`app=antigravity`) report it once the terminal
//! answers the `?` query; Codex reports it without asking.
//!
//! This file has no wezterm types in it, so the same parser and record set can
//! be used by other terminals that embed wezterm-term.
use std::collections::HashMap;

/// What the terminal sends back to `OSC 7501 ; ? ST`. Nothing from any report
/// is ever written back.
pub const QUERY_REPLY: &str = "\x1b]7501;?\x1b\\";

/// Records kept per terminal. The spec requires at least 64 and allows 256.
const MAX_RECORDS: usize = 64;
const MAX_REPORT: usize = 4096;
const MAX_KEY: usize = 16;
const MAX_APP: usize = 32;
const MAX_TITLE_ENCODED: usize = 256;
const MAX_TITLE: usize = 192;
const MAX_MSG_ENCODED: usize = 2732;
const MAX_MSG: usize = 2048;
const MAX_ID: usize = 128;
const MAX_ID_SEGMENT: usize = 32;
const MAX_ID_DEPTH: usize = 8;

/// Ordered by how much the user needs to know about it: when several records
/// are active, the summary shows the most urgent one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Idle,
    Done,
    Working,
    Error,
    Blocked,
}

impl State {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "idle" => Self::Idle,
            "done" => Self::Done,
            "working" => Self::Working,
            "error" => Self::Error,
            "blocked" => Self::Blocked,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Done => "done",
            Self::Working => "working",
            Self::Error => "error",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Approval to do something.
    Permission,
    /// The user has to type an answer.
    Question,
    /// Login, token or credential.
    Auth,
}

impl Kind {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "permission" => Self::Permission,
            "question" => Self::Question,
            "auth" => Self::Auth,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub state: State,
    pub app: Option<String>,
    /// Only kept for `blocked`.
    pub kind: Option<Kind>,
    /// 0-100, only kept for `working` and `blocked`.
    pub progress: Option<u8>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// Feature detection; answer with [`QUERY_REPLY`].
    Query,
    /// Replace the record `id` ("" is the root record).
    Set { id: String, record: Record },
    /// Remove the record `id` and everything beneath it; `None` removes all.
    Clear { id: Option<String> },
}

/// Parse the body of an OSC 7501 sequence: everything after `7501;`.
/// Returns `None` for reports the spec says to ignore.
pub fn parse(body: &[u8]) -> Option<Report> {
    if body.first() == Some(&b'?') {
        return Some(Report::Query);
    }
    if body.len() > MAX_REPORT {
        return None;
    }
    let body = std::str::from_utf8(body).ok()?;

    let mut pairs: HashMap<&str, &str> = HashMap::new();
    for pair in body.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if key.len() > MAX_KEY {
            return None;
        }
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || !value.bytes().all(is_value_byte)
        {
            continue;
        }
        pairs.insert(key, value);
    }

    let id = match pairs.get("id") {
        Some(id) => Some(valid_id(id)?.to_string()),
        None => None,
    };
    let state = match *pairs.get("state")? {
        "clear" => return Some(Report::Clear { id }),
        s => State::parse(s)?,
    };

    let app = match pairs.get("app") {
        Some(app) if app.len() > MAX_APP => return None,
        Some(app) if !app.is_empty() && app.bytes().all(is_name_byte) => Some(app.to_string()),
        _ => None,
    };
    let kind = match state {
        State::Blocked => pairs.get("kind").and_then(|k| Kind::parse(k)),
        _ => None,
    };
    let progress = match state {
        State::Working | State::Blocked => pairs
            .get("progress")
            .and_then(|p| p.parse::<u8>().ok())
            .filter(|p| *p <= 100),
        _ => None,
    };
    let title = text(pairs.get("title"), MAX_TITLE_ENCODED, MAX_TITLE)?;
    let msg = text(pairs.get("msg"), MAX_MSG_ENCODED, MAX_MSG)?;

    Some(Report::Set {
        id: id.unwrap_or_default(),
        record: Record {
            state,
            app,
            kind,
            progress,
            title,
            msg,
        },
    })
}

fn is_value_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b)
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_.+-".contains(&b)
}

fn valid_id(id: &str) -> Option<&str> {
    let segments = id.split('/');
    let ok = id.len() <= MAX_ID
        && segments.clone().count() <= MAX_ID_DEPTH
        && segments
            .into_iter()
            .all(|s| !s.is_empty() && s.len() <= MAX_ID_SEGMENT && s.bytes().all(is_name_byte));
    ok.then_some(id)
}

/// Decode a base64 text value. `Some(None)` when absent or empty, `None` when
/// the whole report has to be discarded.
fn text(value: Option<&&str>, max_encoded: usize, max_decoded: usize) -> Option<Option<String>> {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Some(None);
    };
    if value.len() > max_encoded {
        return None;
    }
    let bytes = decode_base64(value)?;
    if bytes.len() > max_decoded {
        return None;
    }
    let s = String::from_utf8(bytes).ok()?;
    if s.chars().any(char::is_control) {
        return None;
    }
    Some(Some(s))
}

/// Standard alphabet, padding optional.
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    // A single leftover character can't encode a whole byte
    if bits >= 6 {
        return None;
    }
    Some(out)
}

/// What a tab should show: the most urgent record, with the app inherited
/// from the nearest ancestor when the record itself has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub state: State,
    pub app: Option<String>,
    pub kind: Option<Kind>,
    pub progress: Option<u8>,
    /// The root record's title.
    pub title: Option<String>,
    pub msg: Option<String>,
    /// The program has gone back to the shell since it last reported; only
    /// `done` and `error` are left (see [`Records::program_exited`]).
    pub exited: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Records {
    records: HashMap<String, (Record, u64)>,
    clock: u64,
    exited: bool,
}

impl Records {
    /// Returns true when something changed.
    pub fn apply(&mut self, report: Report) -> bool {
        match report {
            Report::Query => false,
            Report::Set { id, record } => {
                if self.records.get(&id).map(|(r, _)| r) == Some(&record) {
                    return false;
                }
                // A report comes from a running program
                self.exited = false;
                self.clock += 1;
                self.records.insert(id.clone(), (record, self.clock));
                if self.records.len() > MAX_RECORDS {
                    let oldest = self
                        .records
                        .iter()
                        .filter(|(k, _)| **k != id)
                        .min_by_key(|(_, (_, at))| *at)
                        .map(|(k, _)| k.clone());
                    if let Some(oldest) = oldest {
                        self.records.remove(&oldest);
                    }
                }
                true
            }
            Report::Clear { id: None } => self.reset(),
            Report::Clear { id: Some(id) } => {
                let before = self.records.len();
                let prefix = format!("{id}/");
                self.records
                    .retain(|k, _| *k != id && !k.starts_with(&prefix));
                self.records.len() != before
            }
        }
    }

    /// A new shell prompt (OSC 133 A) or the program exited: whatever was
    /// working or waiting for the user is over. `done` and `error` stay.
    pub fn prompt(&mut self) -> bool {
        let before = self.records.len();
        self.records
            .retain(|_, (r, _)| !matches!(r.state, State::Working | State::Blocked));
        self.records.len() != before
    }

    /// The program went back to the shell without clearing what it reported:
    /// agy 1.5 reports `idle` as it quits, and a crash clears nothing. Drop
    /// everything but `done` and `error`, which the user has not looked at
    /// yet, and remember that the program is gone.
    pub fn program_exited(&mut self) -> bool {
        let before = self.records.len();
        self.records
            .retain(|_, (r, _)| matches!(r.state, State::Done | State::Error));
        let changed = self.records.len() != before || (!self.exited && !self.records.is_empty());
        self.exited = true;
        changed
    }

    /// Whether a record would go away if the program exited: something is
    /// idle, working or waiting for the user.
    pub fn has_running(&self) -> bool {
        self.records
            .values()
            .any(|(r, _)| !matches!(r.state, State::Done | State::Error))
    }

    /// RIS.
    pub fn reset(&mut self) -> bool {
        let changed = !self.records.is_empty();
        self.records.clear();
        self.exited = false;
        changed
    }

    pub fn summary(&self) -> Option<Summary> {
        // Most urgent first; on a tie the root wins, then the latest update
        let (id, (record, _)) =
            self.records
                .iter()
                .max_by(|(a_id, (a, a_at)), (b_id, (b, b_at))| {
                    a.state
                        .cmp(&b.state)
                        .then_with(|| a_id.is_empty().cmp(&b_id.is_empty()))
                        .then_with(|| a_at.cmp(b_at))
                })?;
        let app = record.app.clone().or_else(|| {
            let mut parent = id.as_str();
            loop {
                parent = match parent.rfind('/') {
                    Some(i) => &parent[..i],
                    None if parent.is_empty() => return None,
                    None => "",
                };
                if let Some(app) = self.records.get(parent).and_then(|(r, _)| r.app.clone()) {
                    return Some(app);
                }
            }
        });
        Some(Summary {
            state: record.state,
            app,
            kind: record.kind,
            progress: record.progress,
            title: self.records.get("").and_then(|(r, _)| r.title.clone()),
            msg: record.msg.clone(),
            exited: self.exited,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(body: &str) -> (String, Record) {
        match parse(body.as_bytes()) {
            Some(Report::Set { id, record }) => (id, record),
            other => panic!("{}: {:?}", body, other),
        }
    }

    #[test]
    fn claude_code_reports() {
        assert_eq!(parse(b"?"), Some(Report::Query));
        let (id, r) = set("state=idle:app=claude-code");
        assert_eq!(id, "");
        assert_eq!(r.state, State::Idle);
        assert_eq!(r.app.as_deref(), Some("claude-code"));

        // Codex 0.177: a startup dialog is a child record of its own
        let (id, r) = set("state=blocked:app=codex:kind=permission:id=startup/trust");
        assert_eq!((id.as_str(), r.kind), ("startup/trust", Some(Kind::Permission)));

        // "trust this folder" -> base64
        let (_, r) =
            set("state=blocked:app=claude-code:kind=permission:msg=dHJ1c3QgdGhpcyBmb2xkZXI");
        assert_eq!(r.kind, Some(Kind::Permission));
        assert_eq!(r.msg.as_deref(), Some("trust this folder"));
    }

    #[test]
    fn malformed() {
        // Unknown state, bad id, control character in msg ("a\nb")
        assert_eq!(parse(b"state=sleeping:app=x"), None);
        assert_eq!(parse(b"state=working:id=a//b"), None);
        assert_eq!(parse(b"state=working:msg=YQpi"), None);
        // Bad pairs are skipped, unknown keys ignored, kind only with blocked
        let (_, r) = set("state=working: junk :Foo=1:kind=question:progress=101:x=y");
        assert_eq!((r.kind, r.progress), (None, None));
        let (_, r) = set(" state = done : app = pi ");
        assert_eq!((r.state, r.app.as_deref()), (State::Done, Some("pi")));
    }

    #[test]
    fn records_and_summary() {
        let mut rs = Records::default();
        assert!(rs.apply(parse(b"state=done:app=claude-code").unwrap()));
        assert!(!rs.apply(parse(b"state=done:app=claude-code").unwrap()));
        assert!(rs.apply(parse(b"state=working:id=agent/1").unwrap()));
        let s = rs.summary().unwrap();
        assert_eq!(s.state, State::Working);
        assert_eq!(s.app.as_deref(), Some("claude-code"));

        rs.apply(parse(b"state=blocked:id=agent/2:kind=question").unwrap());
        assert_eq!(rs.summary().unwrap().kind, Some(Kind::Question));

        // Clearing a parent clears its children
        assert!(rs.apply(parse(b"state=clear:id=agent").unwrap()));
        assert_eq!(rs.summary().unwrap().state, State::Done);

        rs.apply(parse(b"state=working:app=pi").unwrap());
        assert!(rs.prompt());
        assert_eq!(rs.summary(), None);

        rs.apply(parse(b"state=error:app=pi").unwrap());
        assert!(!rs.prompt());
        assert!(rs.apply(parse(b"state=clear").unwrap()));
        assert_eq!(rs.summary(), None);
    }

    #[test]
    fn program_exited() {
        // agy 1.5 quits with an idle report and no clear
        let mut rs = Records::default();
        rs.apply(parse(b"state=idle:app=antigravity").unwrap());
        assert!(rs.has_running());
        assert!(rs.program_exited());
        assert_eq!(rs.summary(), None);
        assert!(!rs.has_running());
        assert!(!rs.program_exited());

        // done and error stay for the user to see, marked as exited
        rs.apply(parse(b"state=done:app=codex").unwrap());
        rs.apply(parse(b"state=working:id=task/1").unwrap());
        assert!(!rs.summary().unwrap().exited);
        assert!(rs.program_exited());
        let s = rs.summary().unwrap();
        assert_eq!((s.state, s.exited), (State::Done, true));
        assert!(!rs.has_running());

        // the next report comes from a running program again
        rs.apply(parse(b"state=idle:app=pi").unwrap());
        assert!(!rs.summary().unwrap().exited);
    }
}
