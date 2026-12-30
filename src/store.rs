//! SQLite state. It holds what arcgentic itself decided; whether a session is
//! still running is always read from the app's own record, never stored.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

use crate::ticket::{Client, Kind, Other, Spec};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Ordered schema steps; `PRAGMA user_version` is the number applied so far.
const MIGRATIONS: [&str; 3] = [V1, V2, V3];

const V1: &str = "
CREATE TABLE tickets (
    project      TEXT NOT NULL,      -- the repository's main folder
    id           TEXT NOT NULL,
    write_seq    INTEGER NOT NULL,   -- goes up on every write; guards against lost updates
    state        TEXT NOT NULL,      -- running | blocked | delivered | accepted | merged | cancelled
    reason       TEXT,               -- why it is blocked or cancelled
    spec         TEXT NOT NULL,      -- front matter as JSON
    spec_hash    TEXT NOT NULL,
    revision     INTEGER NOT NULL,
    snapshot     TEXT NOT NULL,      -- the ticket exactly as the worker got it
    base_sha     TEXT NOT NULL,
    branch       TEXT,
    worktree     TEXT,
    commit_sha   TEXT,
    round        INTEGER NOT NULL,
    reference    TEXT NOT NULL,      -- marks this round in the session record
    round_at     INTEGER NOT NULL,
    session      TEXT,
    lead_client  TEXT,
    lead_session TEXT,
    rejects      INTEGER NOT NULL DEFAULT 0,
    findings     TEXT,               -- a review's answer
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (project, id)
);
CREATE TABLE gate_runs (
    id         INTEGER PRIMARY KEY,
    project    TEXT NOT NULL,
    ticket     TEXT NOT NULL,
    commit_sha TEXT NOT NULL,
    gate       TEXT NOT NULL,
    exit_code  INTEGER NOT NULL,
    ms         INTEGER NOT NULL,
    log        TEXT NOT NULL,
    at         INTEGER NOT NULL
);
CREATE INDEX gate_runs_commit ON gate_runs(project, ticket, commit_sha);
CREATE TABLE events (
    id      INTEGER PRIMARY KEY,
    project TEXT NOT NULL,
    ticket  TEXT NOT NULL,
    at      INTEGER NOT NULL,
    kind    TEXT NOT NULL,
    body    TEXT NOT NULL
);
-- A Claude session blocked in `arcgentic next`, ready to be handed work.
CREATE TABLE waiters (
    id         INTEGER PRIMARY KEY,
    project    TEXT NOT NULL,
    ticket     TEXT,                 -- only this ticket, or any when NULL
    session    TEXT NOT NULL,
    pid        INTEGER NOT NULL,
    message    TEXT,                 -- filled in by the sender
    reference  TEXT,
    taken_at   INTEGER
);
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

const V2: &str = "ALTER TABLE gate_runs ADD COLUMN waited_ms INTEGER NOT NULL DEFAULT 0;";

/// What the session is called in its app.
const V3: &str = "ALTER TABLE tickets ADD COLUMN session_name TEXT;";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// A round is out with a session. Read the session record for how it is going.
    Running,
    Blocked,
    Delivered,
    Accepted,
    Merged,
    Cancelled,
}

impl State {
    const ALL: [Self; 6] = [
        Self::Running,
        Self::Blocked,
        Self::Delivered,
        Self::Accepted,
        Self::Merged,
        Self::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Blocked => "blocked",
            Self::Delivered => "delivered",
            Self::Accepted => "accepted",
            Self::Merged => "merged",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub project: String,
    pub spec: Spec,
    write_seq: i64,
    pub state: State,
    pub reason: Option<String>,
    pub spec_hash: String,
    pub revision: i64,
    pub snapshot: PathBuf,
    pub base_sha: String,
    pub branch: Option<String>,
    pub worktree: Option<PathBuf>,
    pub commit_sha: Option<String>,
    pub round: i64,
    pub reference: String,
    pub round_at: i64,
    pub session: Option<String>,
    pub session_name: Option<String>,
    pub lead_client: Option<Client>,
    pub lead_session: Option<String>,
    pub rejects: i64,
    pub findings: Option<PathBuf>,
}

impl Row {
    pub fn new(project: &str, spec: Spec, snapshot: PathBuf, hash: String, base: String) -> Self {
        Self {
            project: project.into(),
            spec,
            write_seq: 0,
            state: State::Running,
            reason: None,
            spec_hash: hash,
            revision: 1,
            snapshot,
            base_sha: base,
            branch: None,
            worktree: None,
            commit_sha: None,
            round: 1,
            reference: String::new(),
            round_at: now_ms(),
            session: None,
            session_name: None,
            lead_client: None,
            lead_session: None,
            rejects: 0,
            findings: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.spec.id
    }

    /// Nothing is left to do. A review has nothing to merge, so accepting it ends it.
    pub fn is_over(&self) -> bool {
        match self.state {
            State::Merged | State::Cancelled => true,
            State::Accepted => self.spec.kind == Kind::Review,
            _ => false,
        }
    }

    pub fn as_other(&self) -> Other {
        Other {
            spec: self.spec.clone(),
            merged: self.state == State::Merged,
            cancelled: self.state == State::Cancelled,
            delivered: self.commit_sha.is_some() && self.worktree.is_some(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GateRun {
    pub gate: String,
    pub exit_code: i32,
    pub ms: i64,
    pub waited_ms: i64,
    pub log: PathBuf,
}

pub struct Store {
    conn: Connection,
}

const COLUMNS: &str = "project, spec, write_seq, state, reason, spec_hash, revision, snapshot, \
    base_sha, branch, worktree, commit_sha, round, reference, round_at, session, lead_client, \
    lead_session, rejects, findings, session_name";

fn read_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let bad = |e: String| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
    };
    let state: String = r.get(3)?;
    let path = |i: usize| -> rusqlite::Result<Option<PathBuf>> {
        Ok(r.get::<_, Option<String>>(i)?.map(PathBuf::from))
    };
    Ok(Row {
        project: r.get(0)?,
        spec: serde_json::from_str(&r.get::<_, String>(1)?).map_err(|e| bad(e.to_string()))?,
        write_seq: r.get(2)?,
        state: State::ALL
            .into_iter()
            .find(|s| s.as_str() == state)
            .ok_or_else(|| bad(format!("unknown ticket state `{state}`")))?,
        reason: r.get(4)?,
        spec_hash: r.get(5)?,
        revision: r.get(6)?,
        snapshot: path(7)?.unwrap_or_default(),
        base_sha: r.get(8)?,
        branch: r.get(9)?,
        worktree: path(10)?,
        commit_sha: r.get(11)?,
        round: r.get(12)?,
        reference: r.get(13)?,
        round_at: r.get(14)?,
        session: r.get(15)?,
        lead_client: r
            .get::<_, Option<String>>(16)?
            .and_then(|c| Client::parse(&c)),
        lead_session: r.get(17)?,
        rejects: r.get(18)?,
        findings: path(19)?,
        session_name: r.get(20)?,
    })
}

impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Tickets and messages are private: make the file owner-only from the start.
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(file)
            .with_context(|| format!("open {}", file.display()))?;
        let mut conn = Connection::open(file)?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        migrate(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn get(&self, project: &str, id: &str) -> Result<Row> {
        self.find(project, id)?
            .with_context(|| format!("{id} has not been dispatched in this project"))
    }

    pub fn find(&self, project: &str, id: &str) -> Result<Option<Row>> {
        let sql = format!("SELECT {COLUMNS} FROM tickets WHERE project = ?1 AND id = ?2");
        Ok(self
            .conn
            .query_row(&sql, [project, id], read_row)
            .optional()?)
    }

    pub fn list(&self, project: &str) -> Result<Vec<Row>> {
        let sql =
            format!("SELECT {COLUMNS} FROM tickets WHERE project = ?1 ORDER BY created_at, id");
        let mut q = self.conn.prepare(&sql)?;
        let rows = q.query_map([project], read_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The unfinished ticket this session works on, in any project.
    pub fn worked_on_by(&self, session: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM tickets WHERE session = ?1 AND state NOT IN ('merged','cancelled')
                 AND NOT (state = 'accepted' AND json_extract(spec, '$.kind') = 'review')",
                [session],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Insert or update, refusing when someone else wrote in between.
    pub fn save(&self, row: &mut Row) -> Result<()> {
        let n = self.conn.execute(
            "INSERT INTO tickets (project, id, spec, write_seq, state, reason, spec_hash, revision,
                snapshot, base_sha, branch, worktree, commit_sha, round, reference, round_at,
                session, lead_client, lead_session, rejects, findings, session_name, created_at,
                updated_at)
             VALUES (?1,?2,?3,?4 + 1,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,
                ?22,?23,?23)
             ON CONFLICT (project, id) DO UPDATE SET
                spec=excluded.spec, write_seq=excluded.write_seq, state=excluded.state,
                reason=excluded.reason, spec_hash=excluded.spec_hash, revision=excluded.revision,
                snapshot=excluded.snapshot, base_sha=excluded.base_sha, branch=excluded.branch,
                worktree=excluded.worktree, commit_sha=excluded.commit_sha, round=excluded.round,
                reference=excluded.reference, round_at=excluded.round_at, session=excluded.session,
                lead_client=excluded.lead_client, lead_session=excluded.lead_session,
                rejects=excluded.rejects, findings=excluded.findings,
                session_name=excluded.session_name,
                updated_at=excluded.updated_at
             WHERE write_seq = ?4",
            params![
                row.project,
                row.spec.id,
                serde_json::to_string(&row.spec)?,
                row.write_seq,
                row.state.as_str(),
                row.reason,
                row.spec_hash,
                row.revision,
                row.snapshot.to_string_lossy(),
                row.base_sha,
                row.branch,
                row.worktree.as_ref().map(|p| p.to_string_lossy()),
                row.commit_sha,
                row.round,
                row.reference,
                row.round_at,
                row.session,
                row.lead_client.map(Client::as_str),
                row.lead_session,
                row.rejects,
                row.findings.as_ref().map(|p| p.to_string_lossy()),
                row.session_name,
                now_ms(),
            ],
        )?;
        if n == 0 {
            bail!("{} was changed by another command; run it again", row.id());
        }
        row.write_seq += 1;
        Ok(())
    }

    pub fn remove(&self, row: &Row) -> Result<()> {
        self.conn.execute(
            "DELETE FROM tickets WHERE project = ?1 AND id = ?2",
            [&row.project, &row.spec.id],
        )?;
        Ok(())
    }

    pub fn event(&self, row: &Row, kind: &str, body: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO events (project, ticket, at, kind, body) VALUES (?1,?2,?3,?4,?5)",
            params![row.project, row.spec.id, now_ms(), kind, body],
        )?;
        Ok(())
    }

    pub fn events(&self, row: &Row) -> Result<Vec<(i64, String, String)>> {
        let mut q = self.conn.prepare(
            "SELECT at, kind, body FROM events WHERE project = ?1 AND ticket = ?2 ORDER BY id",
        )?;
        let rows = q.query_map([&row.project, &row.spec.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ticket and reason of every rejection in the project, oldest first.
    pub fn rejections(&self, project: &str) -> Result<Vec<(String, String)>> {
        let mut q = self.conn.prepare(
            "SELECT ticket, body FROM events WHERE project = ?1 AND kind = 'rejected' ORDER BY id",
        )?;
        let rows = q.query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn gate_ran(&self, row: &Row, commit: &str, run: &GateRun) -> Result<()> {
        self.conn.execute(
            "INSERT INTO gate_runs (project, ticket, commit_sha, gate, exit_code, ms, log, at, waited_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                row.project,
                row.spec.id,
                commit,
                run.gate,
                run.exit_code,
                run.ms,
                run.log.to_string_lossy(),
                now_ms(),
                run.waited_ms
            ],
        )?;
        Ok(())
    }

    /// The latest run of each gate on exactly this commit.
    pub fn gates_on(&self, row: &Row, commit: &str) -> Result<Vec<GateRun>> {
        let mut q = self.conn.prepare(
            "SELECT gate, exit_code, ms, log, waited_ms FROM gate_runs WHERE id IN (
                SELECT max(id) FROM gate_runs
                WHERE project = ?1 AND ticket = ?2 AND commit_sha = ?3 GROUP BY gate)
             ORDER BY id",
        )?;
        let rows = q.query_map([&row.project, &row.spec.id, commit], |r| {
            Ok(GateRun {
                gate: r.get(0)?,
                exit_code: r.get(1)?,
                ms: r.get(2)?,
                log: PathBuf::from(r.get::<_, String>(3)?),
                waited_ms: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn wait_for_work(&self, project: &str, ticket: Option<&str>, session: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO waiters (project, ticket, session, pid) VALUES (?1,?2,?3,?4)",
            params![project, ticket, session, std::process::id()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn stop_waiting(&self, waiter: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM waiters WHERE id = ?1", [waiter])?;
        Ok(())
    }

    /// Take the message someone left for this waiter.
    pub fn take_work(&self, waiter: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "UPDATE waiters SET taken_at = ?2
                 WHERE id = ?1 AND message IS NOT NULL AND taken_at IS NULL RETURNING message",
                params![waiter, now_ms()],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Hand a message to a live waiter; returns (waiter, its session).
    /// `session` limits it to the one that already works on the ticket.
    pub fn hand_over(
        &self,
        project: &str,
        ticket: &str,
        session: Option<&str>,
        message: &str,
        reference: &str,
    ) -> Result<Option<(i64, String)>> {
        let waiting: Vec<(i64, String, i32)> = {
            let mut q = self.conn.prepare(
                "SELECT id, session, pid FROM waiters
                 WHERE project = ?1 AND message IS NULL AND (ticket = ?2 OR ticket IS NULL)
                   AND (?3 IS NULL OR session = ?3)
                 ORDER BY ticket IS NULL, id",
            )?;
            let rows = q.query_map(params![project, ticket, session], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, session, pid) in waiting {
            // Signal 0 only asks whether the process is there.
            if unsafe { libc::kill(pid, 0) } != 0 {
                self.stop_waiting(id)?;
                continue;
            }
            let n = self.conn.execute(
                "UPDATE waiters SET message = ?2, reference = ?3 WHERE id = ?1 AND message IS NULL",
                params![id, message, reference],
            )?;
            if n == 1 {
                return Ok(Some((id, session)));
            }
        }
        Ok(None)
    }

    pub fn was_taken(&self, waiter: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT taken_at IS NOT NULL FROM waiters WHERE id = ?1",
                [waiter],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(true))
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }
}

/// Bring the database to the newest schema, one transaction per step.
fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let version = tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        bail!(
            "The running version of arcgentic is older than the database (v{version}) and supports up to v{}. \
             If you just upgraded arcgentic, restart the app or session that runs it. Otherwise, upgrade arcgentic.",
            MIGRATIONS.len()
        );
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        tx.execute_batch(sql)
            .with_context(|| format!("migrate to schema v{}", i + 1))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
    }
    Ok(tx.commit()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("a.db")).unwrap();
        (dir, s)
    }

    fn row(id: &str) -> Row {
        let spec = Spec {
            id: id.into(),
            title: "t".into(),
            kind: Kind::Build,
            r#type: None,
            to: Client::Codex,
            model: None,
            effort: None,
            base: Some("main".into()),
            paths: vec!["a/**".into()],
            depends_on: vec![],
            gates: vec![],
            reserves: Default::default(),
            review_of: None,
        };
        Row::new("/p", spec, "/s".into(), "h".into(), "b".into())
    }

    #[test]
    fn a_row_comes_back_as_it_was_saved() {
        let (_d, s) = store();
        let mut r = row("T-1");
        r.worktree = Some("/w".into());
        r.lead_client = Some(Client::Claude);
        r.session_name = Some("n".into());
        s.save(&mut r).unwrap();
        r.state = State::Delivered;
        r.commit_sha = Some("c".into());
        s.save(&mut r).unwrap();
        let back = s.get("/p", "T-1").unwrap();
        assert_eq!(format!("{back:?}"), format!("{r:?}"));
        assert!(s.find("/other", "T-1").unwrap().is_none());
    }

    #[test]
    fn a_stale_copy_cannot_overwrite_a_newer_one() {
        let (_d, s) = store();
        s.save(&mut row("T-1")).unwrap();
        let mut a = s.get("/p", "T-1").unwrap();
        let mut b = s.get("/p", "T-1").unwrap();
        s.save(&mut a).unwrap();
        assert!(s.save(&mut b).is_err());
        assert!(s.save(&mut row("T-1")).is_err(), "a second first dispatch");
    }

    #[test]
    fn v1_gate_runs_survive_migration() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.db");
        let conn = Connection::open(&file).unwrap();
        conn.execute_batch(V1).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO gate_runs (project, ticket, commit_sha, gate, exit_code, ms, log, at)
             VALUES ('/p', 'T-1', 'old', 'test', 3, 42, '/log', 1);",
        )
        .unwrap();
        drop(conn);

        let s = Store::open(&file).unwrap();
        let r = row("T-1");
        let mut runs = s.gates_on(&r, "old").unwrap();
        assert_eq!(runs.len(), 1);
        let mut run = runs.pop().unwrap();
        assert_eq!(run.gate, "test");
        assert_eq!(run.log, Path::new("/log"));
        assert_eq!((run.exit_code, run.ms, run.waited_ms), (3, 42, 0));
        run.waited_ms = 123;
        s.gate_ran(&r, "new", &run).unwrap();
        assert_eq!(s.gates_on(&r, "new").unwrap()[0].waited_ms, 123);
    }

    #[test]
    fn only_the_newest_run_of_a_gate_on_that_commit_counts() {
        let (_d, s) = store();
        let r = row("T-1");
        for (commit, exit_code) in [("old", 0), ("new", 1), ("new", 0)] {
            let run = GateRun {
                gate: "lint".into(),
                exit_code,
                ms: 1,
                waited_ms: 0,
                log: "/l".into(),
            };
            s.gate_ran(&r, commit, &run).unwrap();
        }
        let runs = s.gates_on(&r, "new").unwrap();
        assert_eq!((runs.len(), runs[0].exit_code), (1, 0));
        assert!(s.gates_on(&r, "third").unwrap().is_empty());
    }

    #[test]
    fn work_goes_to_a_live_waiter_once() {
        let (_d, s) = store();
        let w = s.wait_for_work("/p", None, "session-a").unwrap();
        assert!(s.take_work(w).unwrap().is_none());
        let got = s
            .hand_over("/p", "T-1", Some("session-b"), "m", "r")
            .unwrap();
        assert!(got.is_none(), "another session's ticket");
        let got = s.hand_over("/p", "T-1", None, "m", "r").unwrap();
        assert_eq!(got, Some((w, "session-a".into())));
        assert!(s.hand_over("/p", "T-2", None, "m2", "r").unwrap().is_none());
        assert_eq!(s.take_work(w).unwrap().as_deref(), Some("m"));
        assert!(s.was_taken(w).unwrap());
        assert!(s.take_work(w).unwrap().is_none());
    }

    #[test]
    fn a_waiter_whose_process_is_gone_gets_nothing() {
        let (_d, s) = store();
        let w = s.wait_for_work("/p", None, "session-a").unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        s.conn
            .execute(
                "UPDATE waiters SET pid = ?1 WHERE id = ?2",
                [gone.id() as i64, w],
            )
            .unwrap();
        assert!(s.hand_over("/p", "T-1", None, "m", "r").unwrap().is_none());
    }

    #[test]
    fn a_database_from_a_newer_version_is_left_alone() {
        let (d, s) = store();
        s.conn.pragma_update(None, "user_version", 99).unwrap();
        let err = Store::open(&d.path().join("a.db")).err().unwrap();
        assert!(
            err.to_string().contains("restart the app or session"),
            "{err}"
        );
    }
}
