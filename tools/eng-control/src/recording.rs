use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use eng_assets::Revision;
use eng_brick::LinkedRuntime;
use eng_core::{EntitySnapshot, InspectValue, RuntimeError, Tick};
use serde::Serialize;
use serde_json::{Value, json};

use crate::capture::write_atomic;
use crate::codec;
use crate::error::EngineError;
use crate::sha256::hex_digest;

pub const HISTORY_FULL: &str = "reload.history_full";

/// Every call that reached the game: the tick it was for, the control and its
/// arguments, in the order the host played them.
struct Entry {
    tick: u64,
    control: String,
    params: Value,
}

#[derive(Serialize)]
struct Header<'a> {
    recording: u32,
    start: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    assets: Option<&'a [Publication]>,
}

#[derive(Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Publication {
    pub from: u64,
    pub digest: String,
}

pub(crate) struct SavedPack {
    header: Box<[u8]>,
    file_digests: Vec<String>,
}

#[derive(Default)]
pub(crate) struct RevisionHistory {
    kept_bytes: u64,
    publications: Vec<Publication>,
    packs: BTreeMap<String, SavedPack>,
    files: BTreeMap<String, Arc<[u8]>>,
}

impl RevisionHistory {
    pub(crate) fn prepare(&self, revision: &Revision) -> Result<SavedPack, EngineError> {
        let file_digests =
            self.checked_file_digests(revision.files().values().map(AsRef::as_ref))?;
        let mut header = revision.pack();
        let payload: usize = revision.files().values().map(|file| file.len()).sum();
        header.truncate(header.len() - payload);
        Ok(SavedPack {
            header: header.into_boxed_slice(),
            file_digests,
        })
    }

    fn checked_file_digests<'a>(
        &self,
        files: impl Iterator<Item = &'a [u8]>,
    ) -> Result<Vec<String>, EngineError> {
        let mut total = self.kept_bytes;
        let mut added = BTreeSet::new();
        let mut keys = Vec::new();
        for bytes in files {
            let key = hex_digest(bytes);
            if !self.files.contains_key(&key) && added.insert(key.clone()) {
                total += bytes.len() as u64;
            }
            keys.push(key);
        }
        if total > 1 << 30 {
            return Err(EngineError::session_state(
                HISTORY_FULL,
                "Keeping this revision would take the recording past 1 GiB.",
                "Use record to save this run, then reload --restart.",
            ));
        }
        Ok(keys)
    }

    pub(crate) fn publish(&mut self, from: u64, revision: &Revision) {
        self.publications.push(Publication {
            from,
            digest: revision.digest().to_owned(),
        });
    }

    pub(crate) fn keep(&mut self, revision: &Revision, pack: SavedPack) {
        self.files.extend(
            pack.file_digests
                .iter()
                .cloned()
                .zip(revision.files().values().cloned()),
        );
        self.kept_bytes = self.files.values().map(|file| file.len() as u64).sum();
        self.packs.insert(revision.digest().to_owned(), pack);
    }

    pub(crate) fn discard_unpublished(&mut self) {
        let used: BTreeSet<_> = self.publications.iter().map(|p| &p.digest).collect();
        self.packs.retain(|key, _| used.contains(key));
        let files: BTreeSet<_> = self
            .packs
            .values()
            .flat_map(|pack| &pack.file_digests)
            .collect();
        self.files.retain(|key, _| files.contains(key));
        self.kept_bytes = self.files.values().map(|file| file.len() as u64).sum();
    }

    pub(crate) fn bytes(&self, digest: &str) -> Vec<u8> {
        let pack = &self.packs[digest];
        std::iter::once(pack.header.as_ref())
            .chain(pack.file_digests.iter().map(|key| self.files[key].as_ref()))
            .collect::<Vec<_>>()
            .concat()
    }

    fn write(&self, out: &Path) -> Result<&[Publication], EngineError> {
        let dir = out.with_added_extension("assets");
        fs::create_dir_all(&dir).map_err(|error| write_error(&dir, error))?;
        let used: BTreeSet<_> = self.publications.iter().map(|p| &p.digest).collect();
        for digest in used {
            let path = dir.join(format!("{digest}.pack"));
            let bytes = self.bytes(digest);
            write_atomic(&path, &bytes).map_err(|error| write_error(&path, error))?;
        }
        Ok(&self.publications)
    }
}

fn write_error(path: &Path, error: std::io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("The recording could not be written: {error}"),
        "Pass a path whose folder exists and can be written to.",
    )
    .with_file(path.display().to_string())
}

#[derive(Serialize)]
struct Call<'a> {
    control: &'a str,
    params: &'a Value,
}

#[derive(Serialize)]
struct Span<'a> {
    from: u64,
    to: u64,
    calls: Vec<Call<'a>>,
}

#[derive(Serialize)]
struct End<'a> {
    end: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<&'a str>,
}

/// One line of a replay that has not run yet: every tick from `from` to `to`
/// gets these calls, in this order.
pub(crate) struct Pending {
    pub from: u64,
    pub to: u64,
    pub calls: Vec<(String, Value)>,
}

/// A game and what it did. Nothing reaches the inner runtime without being
/// written down, because every host path goes through here.
pub struct Recorded {
    pub(crate) hosted: Option<Box<crate::reload::Hosted>>,
    runtime: LinkedRuntime,
    started_at: u64,
    start: String,
    log: Vec<Entry>,
    failed: Option<(u64, EngineError)>,
    /// The lines of a replay that have not run yet.
    pending: VecDeque<Pending>,
}

impl Recorded {
    pub fn new(runtime: LinkedRuntime) -> Self {
        let start = fingerprint(&runtime.inspect().unwrap_or_default());
        Self {
            hosted: None,
            started_at: runtime.tick().0,
            runtime,
            start,
            log: Vec::new(),
            failed: None,
            pending: VecDeque::new(),
        }
    }

    /// Lines of a replay still to play. `step` sends the calls of one tick in
    /// it, after those already queued for that tick.
    pub(crate) fn queue_replay(&mut self, spans: Vec<Pending>) {
        self.pending = spans.into_iter().collect();
    }

    pub(crate) fn replay_pending(&self) -> bool {
        !self.pending.is_empty()
            || self
                .hosted
                .as_ref()
                .is_some_and(|host| host.replay_pending())
    }

    pub(crate) fn cancel_replay(&mut self) {
        self.pending.clear();
        if let Some(host) = &mut self.hosted {
            host.cancel_replay();
        }
    }

    /// The game itself, for reading.
    pub fn runtime(&self) -> &LinkedRuntime {
        &self.runtime
    }

    pub(crate) fn is_failed(&self) -> bool {
        self.failed.is_some() || self.runtime.is_failed()
    }

    pub(crate) fn stop_reason(&self) -> Option<String> {
        self.failed.as_ref().map(|(tick, error)| {
            format!(
                "Game stopped at tick {tick} ({}): {}",
                error.code, error.message
            )
        })
    }

    fn require_active(&self) -> Result<(), EngineError> {
        if self.is_failed() {
            return Err(EngineError::new(
                crate::ErrorClass::Runtime,
                "runtime.failed",
                "The game stopped after a failure.",
                "Fix the cause and restart the game.",
            ));
        }
        Ok(())
    }

    /// Plays one control call. Refused calls are neither queued nor written.
    pub fn call(&mut self, address: &str, tick: Tick, params: &Value) -> Result<(), EngineError> {
        self.require_active()?;
        let descriptors = self.runtime.controls().describe();
        let descriptor = descriptors
            .iter()
            .find(|d| d.address == address)
            .ok_or_else(|| {
                EngineError::usage(
                    "control.unknown",
                    format!("No linked control at {address:?}."),
                    "Use `schema` with target 'session' to discover valid control addresses.",
                )
            })?;
        let args = codec::decode_args(&descriptor.params, params, |bits| {
            self.runtime.entity_from_bits(bits)
        })?;
        self.runtime.enqueue(address, tick, &args)?;
        self.log.push(Entry {
            tick: tick.0,
            control: address.to_owned(),
            params: params.clone(),
        });
        Ok(())
    }

    pub fn step(&mut self) -> Result<(), EngineError> {
        self.require_active()?;
        let next = self.runtime.tick().0 + 1;
        if let Some(hosted) = &mut self.hosted {
            hosted.publish(next).inspect_err(|error| {
                self.failed = Some((next, error.clone()));
            })?;
        }
        if let Some(span) = self.pending.front()
            && next >= span.from
        {
            let calls = span.calls.clone();
            if next == span.to {
                self.pending.pop_front();
            }
            for (control, params) in calls {
                self.call(&control, Tick(next), &params)?;
            }
        }
        self.runtime
            .step()
            .map_err(|error| self.stopped(error, next))?;
        Ok(())
    }

    pub fn draw(&mut self) -> Result<(), EngineError> {
        self.require_active()?;
        let drawn = self.runtime.tick().0;
        self.runtime
            .draw()
            .map_err(|error| self.stopped(error, drawn))
    }

    /// A failure poisons the runtime; that tick belongs to the recording. The
    /// first failure stays: asking a poisoned game again fails again, and that
    /// is not a new end.
    fn stopped(&mut self, error: RuntimeError, tick: u64) -> EngineError {
        let error = EngineError::from(error);
        if self.failed.is_none() {
            self.failed = Some((tick, error.clone()));
        }
        error
    }

    /// Writes every call up to the end as a JSON-lines file. The file appears
    /// whole or not at all.
    pub fn record(&self, out: &Path) -> Result<Value, EngineError> {
        if self.started_at != 0 {
            return Err(EngineError::session_state(
                "record.late_start",
                format!(
                    "Recording started when the game was already at tick {}.",
                    self.started_at
                ),
                "Start recording before the first tick, or replay the game from tick 0.",
            ));
        }
        let end = self
            .failed
            .as_ref()
            .map_or(self.runtime.tick().0, |(tick, _)| *tick);
        let state = self
            .failed
            .is_none()
            .then(|| fingerprint(&self.runtime.inspect().unwrap_or_default()));
        let end_line = match &self.failed {
            Some((tick, error)) => End {
                end: *tick,
                state: None,
                failed: Some(error.code.as_str()),
            },
            None => End {
                end,
                state: state.as_deref(),
                failed: None,
            },
        };
        // Group the calls by the tick they were for, in tick order.
        let mut ticks: Vec<u64> = self
            .log
            .iter()
            .map(|entry| entry.tick)
            .filter(|tick| *tick <= end)
            .collect();
        ticks.sort_unstable();
        ticks.dedup();
        let mut text = line(&Header {
            recording: 1,
            start: &self.start,
            assets: self
                .hosted
                .as_ref()
                .map(|hosted| hosted.history().write(out))
                .transpose()?,
        })?;
        text.push('\n');
        // Consecutive ticks with the same calls share one line. A tick without
        // calls is never part of one.
        let mut open: Option<Span<'_>> = None;
        let close = |open: &mut Option<Span<'_>>, text: &mut String| -> Result<(), EngineError> {
            if let Some(span) = open.take() {
                text.push_str(&line(&span)?);
                text.push('\n');
            }
            Ok(())
        };
        for tick in ticks {
            let calls: Vec<Call<'_>> = self
                .log
                .iter()
                .filter(|entry| entry.tick == tick)
                .map(|entry| Call {
                    control: &entry.control,
                    params: &entry.params,
                })
                .collect();
            let extends = open.as_ref().is_some_and(|span| {
                span.to + 1 == tick
                    && span.calls.len() == calls.len()
                    && span
                        .calls
                        .iter()
                        .zip(calls.iter())
                        .all(|(a, b)| a.control == b.control && a.params == b.params)
            });
            match extends {
                true => {
                    if let Some(span) = open.as_mut() {
                        span.to = tick;
                    }
                }
                false => {
                    close(&mut open, &mut text)?;
                    open = Some(Span {
                        from: tick,
                        to: tick,
                        calls,
                    });
                }
            }
        }
        close(&mut open, &mut text)?;
        text.push_str(&line(&end_line)?);
        text.push('\n');
        write_atomic(out, text.as_bytes()).map_err(|error| write_error(out, error))?;
        Ok(json!({
            "path": out.display().to_string(),
            "ticks": end,
        }))
    }
}

/// One JSON object as text. Serializing plain values cannot fail, but an
/// error is reported rather than hidden.
fn line(value: &impl Serialize) -> Result<String, EngineError> {
    serde_json::to_string(value).map_err(|error| {
        EngineError::io(
            "io.failed",
            format!("The recording could not be written: {error}"),
            "Report this; it should not happen.",
        )
    })
}

/// The SHA-256 of the entities, so two runs can be compared by one text. Every
/// visible difference changes it: the length of each text, a tag for each kind
/// of value and the exact bits of each number.
pub fn fingerprint(entities: &[EntitySnapshot]) -> String {
    let mut bytes = Vec::new();
    let text = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    };
    for entity in entities {
        bytes.extend_from_slice(&entity.id.to_bits().to_le_bytes());
        text(&mut bytes, &entity.kind);
        for (name, value) in &entity.values {
            text(&mut bytes, name);
            match value {
                InspectValue::Null => bytes.push(0),
                InspectValue::Bool(it) => bytes.extend_from_slice(&[1, u8::from(*it)]),
                InspectValue::I64(it) => {
                    bytes.push(2);
                    bytes.extend_from_slice(&it.to_le_bytes());
                }
                InspectValue::U64(it) => {
                    bytes.push(3);
                    bytes.extend_from_slice(&it.to_le_bytes());
                }
                InspectValue::F32(it) => {
                    bytes.push(4);
                    bytes.extend_from_slice(&it.to_bits().to_le_bytes());
                }
                InspectValue::String(it) => {
                    bytes.push(5);
                    text(&mut bytes, it);
                }
                InspectValue::Entity(it) => {
                    bytes.push(6);
                    bytes.extend_from_slice(&it.to_bits().to_le_bytes());
                }
            }
        }
    }
    hex_digest(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eng_brick::{GameManifest, NativeBrick, link};
    use eng_core::SystemError;

    impl RevisionHistory {
        pub(crate) fn simulate_remaining_bytes(&mut self, bytes: u64) {
            self.kept_bytes = (1 << 30) - bytes;
        }

        pub(crate) fn simulate_more_kept_bytes(&mut self, bytes: u64) {
            self.kept_bytes += bytes;
        }
    }

    #[test]
    fn step_opens_one_tick_and_a_failed_game_takes_no_more_calls() -> Result<(), EngineError> {
        let game = GameManifest::parse("game.toml", "[bricks.probe]\nversion = '0.1.0'")?;
        let brick = NativeBrick::new(
            "brick.toml",
            "name = 'probe'\nversion = '0.1.0'\n[systems.paint]\nphase = 'draw'",
            |brick| {
                brick.draw("paint", || {
                    Err(SystemError::new(
                        "draw.failed",
                        "Failed to draw.",
                        "Restart.",
                    ))
                });
                Ok(())
            },
        )?;
        let mut recorded = Recorded::new(link(&game, &[brick])?.initialize()?);
        recorded.step()?;
        assert_eq!(recorded.runtime().tick(), Tick(1));
        assert_eq!(
            recorded.draw().map_err(|e| e.code),
            Err("runtime.system_failed".into())
        );
        assert_eq!(
            recorded
                .call("probe/unknown", Tick(2), &json!({}))
                .map_err(|e| e.code),
            Err("runtime.failed".into())
        );
        assert_eq!(
            recorded.step().map_err(|e| e.code),
            Err("runtime.failed".into())
        );
        assert_eq!(recorded.runtime().tick(), Tick(1));
        Ok(())
    }

    #[test]
    fn a_history_past_1_gib_is_refused() -> Result<(), EngineError> {
        let shared = b"abc".as_slice();
        let history = RevisionHistory {
            kept_bytes: 1_073_741_819,
            files: BTreeMap::from([(hex_digest(shared), Arc::from(shared))]),
            ..RevisionHistory::default()
        };
        history.checked_file_digests([shared, b"def", b"gh", b"def"].into_iter())?;
        let error = history
            .checked_file_digests([shared, b"def", b"ghi"].into_iter())
            .err();
        assert_eq!(
            error.as_ref().map(|e| e.code.as_str()),
            Some("reload.history_full")
        );
        assert_eq!(
            error.map(|e| e.class()),
            Some(crate::ErrorClass::SessionState)
        );
        Ok(())
    }

    #[test]
    fn a_full_history_tells_a_session_to_record_and_reload_restart() {
        let history = RevisionHistory {
            kept_bytes: 1 << 30,
            ..RevisionHistory::default()
        };
        let refused = history
            .checked_file_digests([b"a".as_slice()].into_iter())
            .err();
        assert_eq!(
            json!(refused),
            json!({
                "code": "reload.history_full",
                "message": "Keeping this revision would take the recording past 1 GiB.",
                "hint": "Use record to save this run, then reload --restart.",
            })
        );
    }

    #[test]
    fn cancelled_revisions_release_only_their_unshared_files() {
        let mut history = RevisionHistory::default();
        for (digest, keys) in [("first", ["a", "b"]), ("pending", ["b", "c"])] {
            history.packs.insert(
                digest.into(),
                SavedPack {
                    header: Box::default(),
                    file_digests: keys.into_iter().map(String::from).collect(),
                },
            );
        }
        history.files = ["a", "b", "c"]
            .into_iter()
            .map(|key| (key.into(), Arc::from(key.as_bytes())))
            .collect();
        history.kept_bytes = 3;
        history.publications.push(Publication {
            from: 0,
            digest: "first".into(),
        });
        history.discard_unpublished();
        assert_eq!(history.kept_bytes, 2);
        assert_eq!(history.bytes("first"), b"ab");
        assert!(!history.packs.contains_key("pending"));
        assert!(!history.files.contains_key("c"));
    }
}
