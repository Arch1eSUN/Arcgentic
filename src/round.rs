//! What one round of a ticket looks like in an app's session record.
//!
//! A round starts at the message carrying our `reference`. Only what comes after
//! it counts: after a rejection, the previous round's result line is still in the
//! same record and must not be taken for the new answer.

use serde_json::Value;

/// A Claude session that ended its turn may still be waiting on its own background
/// work, so a missing result line only counts after this long without activity.
pub const CLAUDE_IDLE_MS: i64 = 120_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The app has not picked the message up.
    Waiting,
    Running,
    Done,
    Blocked(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Done,
    Blocked(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Turn {
    Open,
    Ended { at_ms: i64 },
    Stopped,
}

/// Fed one record at a time.
#[derive(Debug, Clone)]
pub struct Round {
    reference: String,
    ticket: String,
    turn: Option<Turn>,
    answer: Option<Answer>,
    error: Option<String>,
    /// The worker's last message.
    pub last_message: Option<String>,
    /// What the user typed into the session during this round.
    pub interjections: Vec<String>,
    /// Codex only: the settings the app really used for this round.
    pub context: Option<Value>,
    /// Claude only: the model that answered.
    pub model: Option<String>,
}

/// `RESULT ticket=<id> status=done`, or `status=blocked reason=...`.
fn parse_result(message: &str, ticket: &str) -> Option<Answer> {
    let line = message
        .lines()
        .rev()
        .map(|l| l.trim().trim_matches(['`', '*', ' ']))
        .find(|l| l.starts_with("RESULT "))?;
    let rest = line
        .strip_prefix("RESULT ticket=")?
        .strip_prefix(ticket)?
        .strip_prefix(" status=")?;
    if rest == "done" {
        return Some(Answer::Done);
    }
    let why = rest.strip_prefix("blocked")?.trim();
    let why = why.strip_prefix("reason=").unwrap_or(why).trim_matches('"');
    Some(Answer::Blocked(if why.is_empty() {
        "the worker gave no reason".into()
    } else {
        why.into()
    }))
}

/// The text blocks of a message, or the message itself when it is plain text.
fn texts(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// `2026-12-24T00:00:00.000Z` as milliseconds since 1970; 0 for anything else.
fn epoch_ms(stamp: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| stamp.get(r).and_then(|s| s.parse::<i64>().ok());
    let parts = (|| {
        Some((
            n(0..4)?,
            n(5..7)?,
            n(8..10)?,
            n(11..13)?,
            n(14..16)?,
            n(17..19)?,
        ))
    })();
    let Some((year, month, day, h, m, s)) = parts else {
        return 0;
    };
    // Days since 1970, counting years from March so a leap day comes last.
    let (y, mo) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * mo + 2) / 5 + day - 719_469;
    ((days * 24 + h) * 60 + m) * 60_000 + s * 1000 + n(20..23).unwrap_or(0)
}

impl Round {
    pub fn new(reference: &str, ticket: &str) -> Self {
        Self {
            reference: reference.into(),
            ticket: ticket.into(),
            turn: None,
            answer: None,
            error: None,
            last_message: None,
            interjections: Vec::new(),
            context: None,
            model: None,
        }
    }

    pub fn feed_codex(&mut self, record: &Value) {
        let p = &record["payload"];
        if record["type"] == "turn_context" {
            // Written just before the message it belongs to.
            if self.turn.is_none() || self.context.is_none() {
                self.context = Some(p.clone());
            }
            return;
        }
        if record["type"] != "event_msg" {
            return;
        }
        let begun = self.turn.is_some();
        match p["type"].as_str() {
            Some("item_completed") if p["item"]["type"] == "UserMessage" => {
                let text = texts(&p["item"]["content"]);
                if p["item"]["client_id"] == *self.reference || text.contains(&self.reference) {
                    self.begin();
                } else if begun {
                    self.interjections.push(text);
                }
            }
            Some("task_started") if begun => self.turn = Some(Turn::Open),
            Some("error") if begun => self.error = p["message"].as_str().map(str::to_string),
            Some("task_complete") if begun => {
                self.turn = Some(Turn::Ended { at_ms: 0 });
                if let Some(text) = p["last_agent_message"].as_str() {
                    self.said(text);
                }
            }
            Some("turn_aborted") if begun => self.stop(),
            _ => {}
        }
    }

    /// `known` = this record is certainly the worker's (it asked for the ticket
    /// itself), so the reference may also arrive inside a tool result.
    pub fn feed_claude(&mut self, record: &Value, known: bool) {
        if record["isSidechain"] == true {
            return;
        }
        let content = &record["message"]["content"];
        let text = texts(content);
        match record["type"].as_str() {
            Some("user") if text.contains(&self.reference) => self.begin(),
            Some("assistant") if self.turn.is_some() => {
                // `<synthetic>` marks what the app wrote itself, such as an error.
                if let Some(model) = record["message"]["model"]
                    .as_str()
                    .filter(|m| !m.starts_with('<'))
                {
                    self.model = Some(model.into());
                }
                if !text.is_empty() {
                    self.said(&text);
                }
                self.turn = Some(match record["message"]["stop_reason"].as_str() {
                    Some("end_turn") => Turn::Ended {
                        at_ms: record["timestamp"].as_str().map_or(0, epoch_ms),
                    },
                    _ => Turn::Open,
                });
            }
            Some("user") if self.turn.is_some() && !text.is_empty() => {
                if text.starts_with("[Request interrupted") {
                    self.stop();
                    return;
                }
                self.turn = Some(Turn::Open);
                let machine_made =
                    record["isMeta"] == true || text.starts_with("<task-notification");
                if !machine_made {
                    self.interjections.push(text);
                }
            }
            // The ticket came out of `arcgentic next`: a tool result or a queued notice.
            _ if known && self.turn.is_none() && record.to_string().contains(&self.reference) => {
                self.begin();
            }
            _ => {}
        }
    }

    pub fn phase(&self, now_ms: i64) -> Phase {
        let Some(turn) = &self.turn else {
            return Phase::Waiting;
        };
        match (turn, &self.answer) {
            (Turn::Open, _) => Phase::Running,
            (Turn::Stopped, _) => Phase::Blocked("the user stopped the session".into()),
            (Turn::Ended { .. }, Some(Answer::Done)) => Phase::Done,
            (Turn::Ended { .. }, Some(Answer::Blocked(why))) => Phase::Blocked(why.clone()),
            (Turn::Ended { at_ms }, None) if *at_ms > 0 && now_ms - at_ms <= CLAUDE_IDLE_MS => {
                Phase::Running
            }
            (Turn::Ended { .. }, None) => {
                let last = self.error.as_ref().or(self.last_message.as_ref());
                Phase::Blocked(format!(
                    "the session ended without a RESULT line; it last said: {}",
                    last.map_or("nothing", String::as_str)
                ))
            }
        }
    }

    fn begin(&mut self) {
        self.turn = Some(Turn::Open);
        self.answer = None;
        self.error = None;
        self.last_message = None;
        self.interjections.clear();
    }

    fn stop(&mut self) {
        self.turn = Some(Turn::Stopped);
        self.answer = None;
    }

    fn said(&mut self, text: &str) {
        if let Some(answer) = parse_result(text, &self.ticket) {
            self.answer = Some(answer);
        }
        self.last_message = Some(text.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(p: Value) -> Value {
        json!({"type": "event_msg", "timestamp": "2026-12-23T19:38:56.836Z", "payload": p})
    }
    fn started(turn: &str) -> Value {
        event(json!({"type": "task_started", "turn_id": turn}))
    }
    fn user(client_id: &str, text: &str) -> Value {
        event(
            json!({"type": "item_completed", "item": {"type": "UserMessage",
            "client_id": client_id, "content": [{"type": "text", "text": text}]}}),
        )
    }
    fn complete(last: Value) -> Value {
        event(json!({"type": "task_complete", "turn_id": "x", "last_agent_message": last}))
    }
    fn aborted() -> Value {
        event(json!({"type": "turn_aborted", "reason": "interrupted"}))
    }
    fn codex(records: &[Value]) -> Round {
        let mut r = Round::new("ref-2", "T-1");
        records.iter().for_each(|v| r.feed_codex(v));
        r
    }
    fn done() -> Value {
        json!("all good\n\nRESULT ticket=T-1 status=done")
    }

    #[test]
    fn a_round_goes_from_waiting_to_running_to_done() {
        let mut log = vec![started("a")];
        assert_eq!(codex(&log).phase(0), Phase::Waiting);
        log.push(user("ref-2", "go"));
        assert_eq!(codex(&log).phase(0), Phase::Running);
        log.push(complete(done()));
        assert_eq!(codex(&log).phase(0), Phase::Done);
    }

    #[test]
    fn the_last_rounds_result_is_not_this_rounds() {
        let log = [
            started("a"),
            user("ref-1", "go"),
            complete(done()),
            started("b"),
            user("ref-2", "fix it"),
            aborted(),
        ];
        assert!(matches!(codex(&log).phase(0), Phase::Blocked(why) if why.contains("stopped")));
        assert_eq!(codex(&log[..3]).phase(0), Phase::Waiting);
    }

    #[test]
    fn a_session_started_by_hand_is_known_by_the_reference_in_the_text() {
        let log = [
            started("a"),
            user("other", "do this (ref ref-2)"),
            complete(done()),
        ];
        assert_eq!(codex(&log).phase(0), Phase::Done);
    }

    #[test]
    fn ending_without_a_result_line_is_not_success() {
        let r = codex(&[user("ref-2", "go"), complete(json!("I looked around."))]);
        assert!(matches!(r.phase(0), Phase::Blocked(why) if why.contains("I looked around.")));
        let r = codex(&[
            user("ref-2", "go"),
            event(json!({"type": "error", "message": "usage limit reached"})),
            complete(Value::Null),
        ]);
        assert!(matches!(r.phase(0), Phase::Blocked(why) if why.contains("usage limit")));
    }

    #[test]
    fn a_result_for_another_ticket_does_not_count() {
        let r = codex(&[
            user("ref-2", "go"),
            complete(json!("RESULT ticket=T-10 status=done")),
        ]);
        assert!(matches!(r.phase(0), Phase::Blocked(_)));
    }

    #[test]
    fn the_worker_can_say_why_it_is_blocked() {
        let r = codex(&[
            user("ref-2", "go"),
            complete(json!(
                "**`RESULT ticket=T-1 status=blocked reason=no database here`**"
            )),
        ]);
        assert_eq!(r.phase(0), Phase::Blocked("no database here".into()));
    }

    #[test]
    fn what_the_user_types_is_kept_and_does_not_undo_a_result() {
        let mut log = vec![started("a"), user("ref-2", "go"), user("app", "use tabs")];
        assert_eq!(codex(&log).interjections, ["use tabs"]);
        log.push(complete(done()));
        log.push(started("b"));
        log.push(user("app", "thanks"));
        assert_eq!(codex(&log).phase(0), Phase::Running);
        log.push(complete(json!("You're welcome.")));
        assert_eq!(codex(&log).phase(0), Phase::Done);
    }

    #[test]
    fn the_settings_kept_are_the_ones_of_this_round() {
        let ctx = |m: &str| json!({"type": "turn_context", "payload": {"model": m}});
        let r = codex(&[
            ctx("old"),
            user("ref-1", "go"),
            complete(done()),
            started("b"),
            ctx("new"),
            user("ref-2", "go"),
        ]);
        assert_eq!(r.context.unwrap()["model"], "new");
    }

    const T0: &str = "2026-12-24T00:00:00.000Z";
    const T0_MS: i64 = 1_798_070_400_000;

    fn said(text: &str, stop: &str) -> Value {
        json!({"type": "assistant", "timestamp": T0, "message": {"model": "claude-x",
            "stop_reason": stop, "content": [{"type": "text", "text": text}]}})
    }
    fn typed(text: &str) -> Value {
        json!({"type": "user", "timestamp": T0, "message": {"content": text}})
    }
    fn claude(records: &[Value], known: bool) -> Round {
        let mut r = Round::new("ref-2", "T-1");
        records.iter().for_each(|v| r.feed_claude(v, known));
        r
    }

    #[test]
    fn a_claude_session_is_recognised_by_what_the_user_sent() {
        let r = claude(
            &[
                typed("<pasted_content>ref ref-2</pasted_content>"),
                said("RESULT ticket=T-1 status=done", "end_turn"),
            ],
            false,
        );
        assert_eq!(r.phase(T0_MS), Phase::Done);
        assert_eq!(r.model.as_deref(), Some("claude-x"));
    }

    #[test]
    fn a_lead_that_merely_printed_the_reference_is_not_the_worker() {
        let printed = json!({"type": "user", "timestamp": T0, "message": {"content": [
            {"type": "tool_result", "content": "ref-2"}]}});
        let log = [printed, said("RESULT ticket=T-1 status=done", "end_turn")];
        assert_eq!(claude(&log, false).phase(T0_MS), Phase::Waiting);
        assert_eq!(claude(&log, true).phase(T0_MS), Phase::Done);
    }

    #[test]
    fn a_claude_session_waiting_on_its_own_background_work_is_still_running() {
        let r = claude(
            &[typed("ref-2"), said("tests are running", "end_turn")],
            false,
        );
        assert_eq!(r.phase(T0_MS + 1000), Phase::Running);
        assert!(matches!(
            r.phase(T0_MS + CLAUDE_IDLE_MS + 1),
            Phase::Blocked(_)
        ));
    }

    #[test]
    fn stopping_claude_blocks_the_ticket() {
        let r = claude(
            &[
                typed("ref-2"),
                said("working", "tool_use"),
                typed("[Request interrupted by user]"),
            ],
            false,
        );
        assert!(matches!(r.phase(T0_MS), Phase::Blocked(why) if why.contains("stopped")));
        assert!(r.interjections.is_empty());
    }
}
