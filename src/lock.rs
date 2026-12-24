//! Machine-wide locks. The system drops them when the process ends, crash or not.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};

pub struct Lock {
    _file: File,
}

/// Wait for `name`; `waiting` is told once who holds it.
pub fn acquire(dir: &Path, name: &str, waiting: impl FnOnce(&str)) -> Result<Lock> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        bail!("lock name `{name}` may only use letters, digits, `-`, `_` and `.`");
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.lock"));
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    if file.try_lock().is_err() {
        let mut holder = String::new();
        let _ = file.read_to_string(&mut holder);
        waiting(holder.trim());
        file.lock()
            .with_context(|| format!("wait for lock `{name}`"))?;
    }
    let what = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    file.set_len(0)?;
    file.rewind()?;
    writeln!(file, "pid {} ({what})", std::process::id())?;
    Ok(Lock { _file: file })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn the_second_one_waits_until_the_first_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path(), "sim", |_| panic!("free")).unwrap();
        let (tx, rx) = mpsc::channel();
        let path = dir.path().to_path_buf();
        let t = std::thread::spawn(move || {
            let told = tx.clone();
            let _second = acquire(&path, "sim", move |who| {
                told.send(who.to_string()).unwrap();
            })
            .unwrap();
            tx.send("got it".into()).unwrap();
        });
        let holder = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(holder.contains(&std::process::id().to_string()), "{holder}");
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        acquire(dir.path(), "other", |_| panic!("unrelated lock")).unwrap();
        drop(first);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "got it");
        t.join().unwrap();
    }

    #[test]
    fn a_lock_name_cannot_be_a_path() {
        let dir = tempfile::tempdir().unwrap();
        assert!(acquire(dir.path(), "../x", |_| ()).is_err());
    }
}
