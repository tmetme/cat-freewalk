//! The pet's half of the local file bridge.
//!
//! Reads `outbox.jsonl` produced by the companion pipeline (any input adapter
//! -> brain -> Reply) and appends bond/turn bookkeeping back into `state.json`.
//! Nothing here knows which input adapter is active; the bridge is the only
//! contract, exactly as the Python side defines it.
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

const SCHEMA_VERSION: u64 = 1;
/// The pet-side transcript cap. `outbox.jsonl` is append-only on the Python
/// side; we never rewrite it, so a partial tail line is simply skipped.
const MAX_READ_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub text: String,
    pub intent: String,
    pub seq: u64,
    pub bond_delta: f32,
}

#[derive(Debug, Default)]
pub struct Bridge {
    root: PathBuf,
    outbox_offset: u64,
}

impl Bridge {
    /// Opens the default bridge folder `~/.workbuddy-ai/cat-freewalk`. A missing
    /// folder is fine: the pet simply has nothing to say yet.
    pub fn open_default() -> Option<Self> {
        let home = std::env::var_os("HOME")?;
        Some(Self::open(PathBuf::from(home).join(".workbuddy-ai").join("cat-freewalk")))
    }

    pub fn open(root: PathBuf) -> Self {
        Self {
            root,
            outbox_offset: 0,
        }
    }

    /// Replies written since the last call, in order. Never blocks.
    pub fn poll(&mut self) -> Vec<Reply> {
        let path = self.root.join("outbox.jsonl");
        let Ok(mut file) = File::open(&path) else {
            return Vec::new();
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.outbox_offset {
            // Truncated (a fresh bridge): start over.
            self.outbox_offset = 0;
        }
        if file.seek(SeekFrom::Start(self.outbox_offset)).is_err() {
            return Vec::new();
        }
        let remaining = len - self.outbox_offset;
        let mut reader = BufReader::new(file.take(remaining.min(MAX_READ_BYTES)));
        let mut out = Vec::new();
        let mut consumed = 0u64;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(n) => {
                    // Only advance past complete lines; a half-written tail is
                    // re-read next tick.
                    if !line.ends_with('\n') {
                        break;
                    }
                    consumed += n as u64;
                    if let Some(reply) = parse_line(&line) {
                        out.push(reply);
                    }
                }
                Err(_) => break,
            }
        }
        self.outbox_offset += consumed;
        out
    }
}

fn parse_line(line: &str) -> Option<Reply> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("v").and_then(|v| v.as_u64()).unwrap_or(1) != SCHEMA_VERSION {
        return None;
    }
    let text = value.get("text")?.as_str()?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(Reply {
        text,
        intent: value
            .get("intent")
            .and_then(|v| v.as_str())
            .unwrap_or("curious")
            .to_string(),
        seq: value.get("seq").and_then(|v| v.as_u64()).unwrap_or(0),
        bond_delta: value
            .get("bond_delta")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.)
            as f32,
    })
}

/// Bond/turn bookkeeping the pet writes back so the brain can remember how
/// long the user has been around. Best-effort: failures are silent.
impl Bridge {
    pub fn commit_turn(&self, bond_delta: f32) -> Option<f32> {
        let path = self.root.join("state.json");
        let mut state: serde_json::Value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| {
                serde_json::json!({"bond": 0.0, "turns": 0, "last_seen": 0.0})
            });
        let turns = state.get("turns").and_then(|v| v.as_u64()).unwrap_or(0) + 1;
        let bond = (state
            .get("bond")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            + bond_delta as f64)
            .clamp(0., 10.);
        state["turns"] = turns.into();
        state["bond"] = bond.into();
        state["last_seen"] = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.)
            .into();
        let tmp = self.root.join("state.json.tmp");
        if OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .and_then(|mut f| f.write_all(state.to_string().as_bytes()))
            .is_ok()
        {
            let _ = std::fs::rename(&tmp, &path);
        }
        Some(bond as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cc-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_each_reply_exactly_once_across_polls() {
        let root = temp_root("once");
        let outbox = root.join("outbox.jsonl");
        std::fs::write(
            &outbox,
            "{\"v\":1,\"text\":\"主人，我在呢喵～\",\"intent\":\"curious\",\"seq\":1,\"bond_delta\":0.02}\n",
        )
        .unwrap();
        let mut bridge = Bridge::open(root.clone());
        let first = bridge.poll();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].text, "主人，我在呢喵～");
        assert_eq!(first[0].intent, "curious");

        // A second poll with no new data yields nothing.
        assert!(bridge.poll().is_empty());

        // Appending one more line yields only that line.
        let mut f = OpenOptions::new().append(true).open(&outbox).unwrap();
        writeln!(
            f,
            "{{\"v\":1,\"text\":\"你今天辛苦了喵\",\"intent\":\"cuddle\",\"seq\":2,\"bond_delta\":0.05}}"
        )
        .unwrap();
        let second = bridge.poll();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].intent, "cuddle");
        assert!((second[0].bond_delta - 0.05).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn skips_malformed_and_half_written_lines() {
        let root = temp_root("malformed");
        std::fs::write(
            root.join("outbox.jsonl"),
            "not json\n{\"v\":1,\"text\":\"好的喵\",\"intent\":\"meow\",\"seq\":3}\n{\"v\":1,\"text\":\"半行",
        )
        .unwrap();
        let mut bridge = Bridge::open(root.clone());
        let replies = bridge.poll();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].text, "好的喵");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn commit_turn_accumulates_bond_and_counts_turns() {
        let root = temp_root("state");
        let bridge = Bridge::open(root.clone());
        let after1 = bridge.commit_turn(0.02).unwrap();
        let after2 = bridge.commit_turn(0.05).unwrap();
        assert!(after1 > 0.0 && after2 > after1);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("state.json")).unwrap())
                .unwrap();
        assert_eq!(state["turns"], 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
