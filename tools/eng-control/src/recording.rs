//! `record`: writes down what a game did, so it can be played again. One JSON
//! object per line. It knows only control calls; what they mean is the game's.

use std::collections::VecDeque;
use std::path::Path;

use eng_brick::LinkedRuntime;
use eng_core::{EntitySnapshot, InspectValue, RuntimeError, Tick};
use serde::Serialize;
use serde_json::{Value, json};

use crate::capture::write_atomic;
use crate::codec;
use crate::error::EngineError;
use crate::sha256::hex_digest;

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
    runtime: LinkedRuntime,
    started_at: u64,
    start: String,
    log: Vec<Entry>,
    /// The tick and error code when the game stopped working.
    failed: Option<(u64, String)>,
    /// The lines of a replay that have not run yet.
    pending: VecDeque<Pending>,
}

impl Recorded {
    pub fn new(runtime: LinkedRuntime) -> Self {
        let start = fingerprint(&runtime.inspect().unwrap_or_default());
        Self {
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
    }

    /// The game itself, for reading.
    pub fn runtime(&self) -> &LinkedRuntime {
        &self.runtime
    }

    /// Plays one control call. Refused calls are neither queued nor written.
    pub fn call(&mut self, address: &str, tick: Tick, params: &Value) -> Result<(), EngineError> {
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
        let next = self.runtime.tick().0 + 1;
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
        let drawn = self.runtime.tick().0;
        self.runtime
            .draw()
            .map_err(|error| self.stopped(error, drawn))
    }

    /// A failure poisons the runtime; that tick belongs to the recording. The
    /// first failure stays: asking a poisoned game again fails again, and that
    /// is not a new end.
    fn stopped(&mut self, error: RuntimeError, tick: u64) -> EngineError {
        if self.failed.is_none() {
            self.failed = Some((tick, error.code.to_owned()));
        }
        EngineError::from(error)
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
            Some((tick, code)) => End {
                end: *tick,
                state: None,
                failed: Some(code.as_str()),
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
        write_atomic(out, text.as_bytes()).map_err(|error| {
            EngineError::io(
                "io.failed",
                format!("The recording could not be written: {error}"),
                "Pass a path whose folder exists and can be written to.",
            )
            .with_file(out.display().to_string())
        })?;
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
