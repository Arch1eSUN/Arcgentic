//! Session names by the user's own template, so that the sessions arcgentic opens
//! look like the ones the user and their agents name.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The user's own settings for all of their projects, in arcgentic's folder.
const FILE: &str = "config.toml";
const PARTS: [&str; 5] = ["date", "n", "type", "id", "title"];

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Personal {
    sessions: Names,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Names {
    /// Such as `{date}{n}｜{type}｜{id} {title}`.
    name: Option<String>,
    /// Where the days of `{date}` begin, such as `Asia/Shanghai`; the Mac's own if unset.
    timezone: Option<String>,
}

/// A session of the project as its app lists it.
pub struct Listed {
    pub created_ms: i64,
    pub name: String,
}

impl Names {
    pub fn load(data: &Path) -> Result<Self> {
        let file = data.join(FILE);
        let text = match std::fs::read_to_string(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| format!("read {}", file.display()))?,
        };
        Self::parse(&text).with_context(|| format!("read {}", file.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let names = toml::from_str::<Personal>(text)?.sessions;
        for part in names.name.iter().flat_map(|n| n.split('{').skip(1)) {
            let closed = part.split_once('}').map(|(name, _)| name);
            if !closed.is_some_and(|name| PARTS.contains(&name)) {
                bail!(
                    "sessions.name has `{{{part}`; it can use {}",
                    PARTS.map(|p| format!("{{{p}}}")).join(", ")
                );
            }
        }
        // `date` takes a zone it does not know for UTC.
        if let Some(zone) = &names.timezone
            && !Path::new("/usr/share/zoneinfo").join(zone).is_file()
        {
            bail!("sessions.timezone `{zone}` is not a time zone such as Asia/Shanghai");
        }
        Ok(names)
    }

    pub fn configured(&self) -> bool {
        self.name.is_some()
    }

    pub fn need_type(&self) -> bool {
        self.name.as_deref().is_some_and(|n| n.contains("{type}"))
    }

    /// The name of a session created at `at_ms`, given the project's other sessions.
    /// `None`: the user has no template.
    pub fn name(
        &self,
        id: &str,
        title: &str,
        kind: &str,
        at_ms: i64,
        others: &[Listed],
    ) -> Result<Option<String>> {
        let Some(template) = &self.name else {
            return Ok(None);
        };
        let (date, midnight) = self.day(at_ms)?;
        let today: Vec<&Listed> = others.iter().filter(|s| s.created_ms >= midnight).collect();
        let n = number(at_ms, &today, |name| given(template, &date, name));
        // The title comes last: it may contain anything.
        Ok(Some(
            template
                .replace("{date}", &date)
                .replace("{n}", &n.to_string())
                .replace("{type}", kind)
                .replace("{id}", id)
                .replace("{title}", title),
        ))
    }

    /// The day as MMDD, and when it began.
    fn day(&self, at_ms: i64) -> Result<(String, i64)> {
        let mut date = Command::new("/bin/date");
        if let Some(zone) = &self.timezone {
            date.env("TZ", zone);
        }
        let seconds = (at_ms / 1000).to_string();
        let out = date
            .args(["-r", &seconds, "-v0H", "-v0M", "-v0S", "+%m%d %s"])
            .output()
            .context("run date")?;
        let said = String::from_utf8_lossy(&out.stdout);
        let (day, midnight) = said.trim().split_once(' ').context("date said nothing")?;
        Ok((day.into(), midnight.parse::<i64>()? * 1000))
    }
}

/// Sessions count in the order they were created. A number that was given out stays
/// taken, also when sessions before it were deleted.
fn number(at_ms: i64, today: &[&Listed], given: impl Fn(&str) -> Option<u32>) -> u32 {
    let after = |sessions: &[&Listed]| {
        let highest = sessions.iter().filter_map(|s| given(&s.name)).max();
        highest.map_or(0, |n| n + 1)
    };
    let earlier: Vec<&Listed> = today
        .iter()
        .filter(|s| s.created_ms <= at_ms)
        .copied()
        .collect();
    let next = after(&earlier).max(earlier.len() as u32);
    if today.iter().any(|s| given(&s.name) == Some(next)) {
        after(today)
    } else {
        next
    }
}

/// The `{n}` in a name that follows the template on this date.
fn given(template: &str, date: &str, name: &str) -> Option<u32> {
    let (before, after) = template.split_once("{n}")?;
    let rest = name.strip_prefix(&before.replace("{date}", date))?;
    let digits = rest.find(|c: char| !c.is_ascii_digit());
    let (n, rest) = rest.split_at(digits.unwrap_or(rest.len()));
    let literal = after.split('{').next().unwrap_or_default();
    rest.starts_with(literal).then(|| n.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINE: &str = "[sessions]\nname = \"{date}{n}｜{type}｜{id} {title}\"\n\
                        timezone = \"Asia/Shanghai\"";
    /// 2026-11-10 at noon in Shanghai.
    const NOON: i64 = 1_794_283_200_000;
    const HOUR: i64 = 3_600_000;

    fn next(at_ms: i64, others: &[(i64, &str)]) -> String {
        let others: Vec<Listed> = others
            .iter()
            .map(|(created_ms, name)| Listed {
                created_ms: *created_ms,
                name: name.to_string(),
            })
            .collect();
        let names = Names::parse(MINE).unwrap();
        let name = names.name("T-1", "Log {n} in", "FEA", at_ms, &others);
        let name = name.unwrap().unwrap();
        name.split_once('｜').unwrap().0.to_string()
    }

    #[test]
    fn a_name_has_every_part_of_the_template() {
        let names = Names::parse(MINE).unwrap();
        let name = names.name("T-1", "Log {id} in", "FEA", NOON, &[]).unwrap();
        assert_eq!(name.unwrap(), "11100｜FEA｜T-1 Log {id} in");
        let none = Names::parse("").unwrap();
        assert_eq!(none.name("T-1", "x", "", NOON, &[]).unwrap(), None);
    }

    #[test]
    fn the_day_begins_where_the_user_says() {
        // 23:59 and 00:01 in Shanghai are the same day in UTC.
        assert_eq!(next(NOON + 12 * HOUR - 60_000, &[]), "11100");
        assert_eq!(next(NOON + 12 * HOUR + 60_000, &[(NOON, "")]), "11110");
    }

    #[test]
    fn sessions_count_in_the_order_they_were_created() {
        let ten: Vec<(i64, &str)> = (1..=10).map(|i| (NOON - i, "unnamed")).collect();
        assert_eq!(next(NOON, &ten), "111010", "no leading zeroes");
        // One that was created later may already have its number.
        assert_eq!(next(NOON, &[(NOON + 1, "11101｜DOC｜x")]), "11100");
        assert_eq!(next(NOON, &[(NOON + 1, "11100｜DOC｜x")]), "11101");
    }

    #[test]
    fn a_number_is_not_given_twice() {
        assert_eq!(next(NOON, &[(NOON - 1, "11107｜DOC｜x")]), "11108");
        // Yesterday's, the old form without a number, and names of another kind.
        let others = [
            (NOON - 24 * HOUR, "11095｜DOC｜x"),
            (NOON - 1, "1110｜DOC｜x"),
            (NOON - 2, "111099 bottles"),
        ];
        assert_eq!(next(NOON, &others), "11102");
    }
}
