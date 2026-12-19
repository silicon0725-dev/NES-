//! Port of the original PetBrain: deterministic rules, persisted affinity, and dialogue.
use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

const PROGRESS_RETRY: Duration = Duration::from_secs(5);

/// Keep unsaved progress in the brain and retry without stopping the pet.
/// Only affinity is persisted; mood changes alone do not trigger a write.
pub struct ProgressAutosave {
    saved_affinity: i64,
    retry_at: Option<Instant>,
}

impl ProgressAutosave {
    pub fn new(brain: &Brain) -> Self {
        Self {
            saved_affinity: brain.affinity,
            retry_at: None,
        }
    }

    pub fn poll(&mut self, brain: &Brain, path: &Path, now: Instant) -> io::Result<()> {
        if self.retry_at.is_some_and(|at| now < at) {
            return Ok(());
        }
        let result = self.flush(brain, path);
        self.retry_at = result.as_ref().err().map(|_| now + PROGRESS_RETRY);
        result
    }

    /// Attempt any outstanding write immediately, even during the retry delay.
    pub fn flush(&mut self, brain: &Brain, path: &Path) -> io::Result<()> {
        if brain.affinity != self.saved_affinity {
            brain.save(path)?;
            self.saved_affinity = brain.affinity;
        }
        self.retry_at = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mood {
    Idle,
    Happy,
    Dragging,
    Eating,
    Dancing,
}

const PAT: &[&str] = &[
    "唔……头顶暖暖的",
    "再摸一下也可以哦",
    "呼噜呼噜……",
    "今天也辛苦啦",
    "头发要乱掉啦",
    "最喜欢你了",
];
const FEED: &[&str] = &["哇，是小点心！", "啊呜——好吃！", "谢谢你投喂", "能量满满！"];
const DROP: &[&str] = &["咚……头有点晕", "放轻一点嘛", "站稳啦"];
const IDLE: &[&str] = &[
    "陪你待一会儿吧",
    "窗外的云走得好慢",
    "要不要换套新衣服？",
    "嘿嘿，在看什么呀",
];
const DRESS: &[&str] = &["要试试哪一件？", "换装时间！"];

/// Read the original progress.json affinity member without adding a JSON dependency.
fn parse_affinity(text: &str) -> Option<i64> {
    let key = text.find("\"affinity\"")? + "\"affinity\"".len();
    let tail = text[key..].trim_start();
    let tail = tail.strip_prefix(':')?.trim_start();
    let end = tail
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(tail.len());
    if end == 0
        || !matches!(
            tail[end..].trim_start().chars().next(),
            Some(',') | Some('}')
        )
    {
        return None;
    }
    tail[..end].parse().ok()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Brain {
    pub mood: Mood,
    pub affinity: i64,
}

impl Brain {
    pub fn load(path: &Path) -> Self {
        let affinity = std::fs::read_to_string(path)
            .ok()
            .and_then(|data| parse_affinity(&data))
            .unwrap_or(0);
        Self {
            mood: Mood::Idle,
            affinity,
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, format!("{{\n  \"affinity\": {}\n}}\n", self.affinity))?;
        std::fs::rename(tmp, path)
    }

    fn pick<'a>(lines: &'a [&'a str], roll: u64) -> &'a str {
        lines[(roll as usize) % lines.len()]
    }

    pub fn on_pat(&mut self, roll: u64) -> &'static str {
        self.affinity = self.affinity.saturating_add(1);
        self.mood = Mood::Happy;
        Self::pick(PAT, roll)
    }

    pub fn on_feed(&mut self, roll: u64) -> &'static str {
        self.affinity = self.affinity.saturating_add(3);
        self.mood = Mood::Eating;
        Self::pick(FEED, roll)
    }

    pub fn on_drop(&mut self, roll: u64) -> Option<&'static str> {
        self.mood = Mood::Idle;
        (roll % 5 < 2).then(|| Self::pick(DROP, roll / 5))
    }

    pub fn on_dance(&mut self) -> &'static str {
        self.mood = Mood::Dancing;
        "一起跳舞吧！"
    }

    pub fn on_dress(roll: u64) -> &'static str {
        Self::pick(DRESS, roll)
    }

    pub fn maybe_idle_chat(&self, roll: u64) -> Option<&'static str> {
        (self.mood == Mood::Idle && roll % 20 < 7).then(|| Self::pick(IDLE, roll / 20))
    }

    pub fn set_idle(&mut self) {
        self.mood = Mood::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nes-brain-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn parses_only_a_valid_affinity_member() {
        assert_eq!(parse_affinity("{\"affinity\": 42}"), Some(42));
        assert_eq!(
            parse_affinity("{\"other\": 99, \"affinity\": -3}"),
            Some(-3)
        );
        assert_eq!(parse_affinity("{\"affinity\": \"oops\"}"), None);
        assert_eq!(parse_affinity("{\"not_affinity\": 10}"), None);
        assert_eq!(parse_affinity("{\"affinity\": 5oops}"), None);
    }

    #[test]
    fn pat_and_feed_match_original_affinity_and_moods() {
        let mut brain = Brain {
            mood: Mood::Idle,
            affinity: 0,
        };
        assert_eq!(brain.on_pat(0), PAT[0]);
        assert_eq!((brain.affinity, brain.mood), (1, Mood::Happy));
        assert_eq!(brain.on_feed(0), FEED[0]);
        assert_eq!((brain.affinity, brain.mood), (4, Mood::Eating));
    }

    #[test]
    fn drop_probability_and_dance_mood() {
        let mut brain = Brain {
            mood: Mood::Dragging,
            affinity: 9,
        };
        assert_eq!(brain.on_drop(0), Some(DROP[0]));
        assert_eq!(brain.on_drop(2), None);
        assert_eq!(brain.on_dance(), "一起跳舞吧！");
        assert_eq!(brain.mood, Mood::Dancing);
    }

    #[test]
    fn idle_chat_only_in_idle_and_at_35_percent_rate() {
        let mut brain = Brain {
            mood: Mood::Idle,
            affinity: 0,
        };
        assert!(brain.maybe_idle_chat(0).is_some());
        assert!(brain.maybe_idle_chat(7).is_none());
        brain.mood = Mood::Happy;
        assert!(brain.maybe_idle_chat(0).is_none());
        brain.set_idle();
        assert_eq!(brain.mood, Mood::Idle);
    }

    #[test]
    fn autosave_skips_mood_only_changes_and_persists_after_failed_write() {
        let dir = temp_path();
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("progress.json");
        let blocked_tmp = path.with_extension("json.tmp");
        let start = Instant::now();
        let mut brain = Brain::load(&path);
        let mut autosave = ProgressAutosave::new(&brain);

        brain.on_dance();
        autosave.poll(&brain, &path, start).unwrap();
        assert!(!path.exists());

        brain.on_pat(0);
        autosave.poll(&brain, &path, start).unwrap();
        assert_eq!(Brain::load(&path).affinity, 1);

        std::fs::create_dir(&blocked_tmp).unwrap();
        brain.on_feed(0);
        assert!(autosave.poll(&brain, &path, start).is_err());
        brain.on_pat(0);
        std::fs::remove_dir(&blocked_tmp).unwrap();
        autosave
            .poll(
                &brain,
                &path,
                start + PROGRESS_RETRY - Duration::from_millis(1),
            )
            .unwrap();
        assert_eq!(Brain::load(&path).affinity, 1);
        autosave
            .poll(&brain, &path, start + PROGRESS_RETRY)
            .unwrap();
        assert_eq!(Brain::load(&path).affinity, 5);

        std::fs::create_dir(&blocked_tmp).unwrap();
        brain.on_feed(0);
        assert!(autosave
            .poll(&brain, &path, start + PROGRESS_RETRY)
            .is_err());
        std::fs::remove_dir(&blocked_tmp).unwrap();
        autosave.flush(&brain, &path).unwrap();
        assert_eq!(Brain::load(&path).affinity, 8);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn progress_is_roundtripped_and_corruption_defaults_to_zero() {
        let path = temp_path();
        let mut brain = Brain::load(&path);
        brain.affinity = 123;
        brain.save(&path).unwrap();
        assert_eq!(Brain::load(&path).affinity, 123);
        std::fs::write(&path, "invalid").unwrap();
        assert_eq!(Brain::load(&path).affinity, 0);
        let _ = std::fs::remove_file(path);
    }
}
