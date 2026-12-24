//! The testing brick. It holds every check of the suite.
//!
//! While the game runs it checks what a brick can see: the answers of the
//! entities that use it. Afterwards it checks what everyone noted
//! in the log. A brick that breaks a rule stops the game with an error.

use std::collections::BTreeSet;

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Entity, Reader, RuntimeError, Slot, SystemError, Tick, Writer};
use testing_environment::{Environment, Event as Label, Record, What};

pub const NAME: &str = "checker";

publish!(
    /// Asks every entity in the game whether it is there.
    Roll {}
);

publish!(
    /// An entity's answer to `Roll`.
    Here { entity: Entity }
);

publish!(
    /// Asks the game's director how many entities the game started with.
    Census {}
);

publish!(
    /// The director's answer to `Census`.
    Counted { souls: u64 }
);

/// What a scenario should add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub hits: usize,
    /// Hits that arrived after their entity had left.
    pub late: usize,
    pub deaths: usize,
    pub score: u64,
}

fn wrong(message: String) -> SystemError {
    let hint = "The kernel broke a timing rule; see decisions D027, D028 and D040.";
    SystemError::new("checker.rule_broken", message, hint)
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Result<(), SystemError> {
    if got == want {
        return Ok(());
    }
    Err(wrong(format!("{what}: got {got:?}, expected {want:?}.")))
}

/// The brick with its own `brick.toml`, as a real brick ships. The number of
/// entities the game started with is a setting: the brick asks `Census` every
/// tick and the game's director answers `Counted`.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let log = *environment;
    let make = move |brick: &mut eng_core::Brick| {
        brick.prepare(
            "roll",
            |mut out: Writer<Roll>, mut census: Writer<Census>| {
                out.send(Roll {});
                census.send(Census {});
                Ok(())
            },
        );
        brick.react(
            "count",
            move |Tick(tick): Tick, here: Reader<Here>, counted: Reader<Counted>| {
                log.note(Tick(tick), NAME, What::Checked, None);
                let records = log.records();
                // An answer read now was given a tick ago, to a roll sent two ticks ago.
                // Whoever gave it was created before that, so ordered three ticks ago.
                let expected = if tick < 3 {
                    0
                } else {
                    let souls = match counted.read() {
                        [answer] => answer.souls as usize,
                        answers => {
                            return Err(wrong(format!(
                                "Counted answers in tick {tick}: got {}, expected exactly one.",
                                answers.len()
                            )));
                        }
                    };
                    let ordered = records.iter().filter(|record| {
                        record.what == What::Sent(Label::Order) && record.tick + 3 <= tick
                    });
                    let left = records
                        .iter()
                        .filter(|record| record.what == What::Left && record.tick + 2 <= tick);
                    souls + ordered.count() - left.count()
                };
                same(
                    &format!("Entities in tick {tick}"),
                    here.read().len(),
                    expected,
                )?;
                let answers: BTreeSet<_> = here.read().iter().map(|here| here.entity).collect();
                same("Entities that answered once", answers.len(), expected)
            },
        );
        Ok(())
    };
    Ok(
        NativeBrick::new("checker/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Roll>()
            .exports::<Here>()
            .exports::<Census>()
            .exports::<Counted>(),
    )
}

type Verdict = Result<(), String>;

/// The entities a record of this sort names in one tick, sorted.
fn named(records: &[Record], tick: u64, what: What) -> Vec<Entity> {
    let matching = records
        .iter()
        .filter(|record| record.tick == tick && record.what == what);
    let mut named: Vec<_> = matching.filter_map(|record| record.entity).collect();
    named.sort_unstable();
    named
}

/// Checks the whole log once the game has played `ticks` ticks.
pub fn finished(environment: &Environment, ticks: u64, totals: Totals) -> Verdict {
    review(environment, ticks, totals).map_err(|error| error.message)
}

fn review(environment: &Environment, ticks: u64, totals: Totals) -> Result<(), SystemError> {
    let checked = environment.records();
    let checked = checked.iter().filter(|record| record.what == What::Checked);
    same("Ticks the checker saw", checked.count() as u64, ticks)?;
    let records = environment.records();
    let mut found = Totals::default();
    let mut gone = BTreeSet::new();
    for tick in 1..=ticks {
        for label in [Label::Hit, Label::Hurt] {
            let sent = named(&records, tick - 1, What::Sent(label));
            let (late, due): (Vec<_>, Vec<_>) =
                sent.into_iter().partition(|entity| gone.contains(entity));
            if label == Label::Hit {
                found.hits += late.len() + due.len();
                found.late += late.len();
            }
            let handled = named(&records, tick, What::Handled(label));
            same(
                &format!("{label:?} events handled in tick {tick}"),
                handled,
                due,
            )?;
        }
        let died = named(&records, tick, What::Sent(Label::Died));
        for entity in &died {
            // Hit, then lost health, then death: one step per tick.
            let hit =
                tick >= 2 && named(&records, tick - 2, What::Sent(Label::Hit)).contains(entity);
            same(
                &format!("{entity:?} died in tick {tick}, two ticks after a hit"),
                hit,
                true,
            )?;
        }
        found.deaths += died.len();
        for entity in named(&records, tick, What::Left) {
            same(
                &format!("{entity:?} left only once"),
                gone.insert(entity),
                true,
            )?;
        }
        let counted = named(&records, tick, What::Handled(Label::Died));
        same(
            "Deaths counted",
            counted,
            named(&records, tick - 1, What::Sent(Label::Died)),
        )?;
    }
    let mut scores = records.iter().filter_map(|record| match record.what {
        What::Score(score) => Some(score),
        _ => None,
    });
    found.score = scores.next_back().unwrap_or_default();
    same("Totals", found, totals)?;
    pictures(environment, &records)
}

/// Each drawing shows the latest tick: the marks entities sent the tick before,
/// however many ticks or drawings passed since.
fn pictures(environment: &Environment, records: &[Record]) -> Result<(), SystemError> {
    for picture in environment.pictures() {
        let arrived = records.iter().filter(|record| {
            record.what == What::Sent(Label::Mark) && record.tick + 1 == picture.tick
        });
        let what = format!("Marks drawn in tick {}", picture.tick);
        same(&what, picture.marks, arrived.count())?;
    }
    Ok(())
}

/// Two runs did the same things on the same ticks. Order inside a tick is free
/// for bricks that share nothing.
pub fn same_game(a: &Environment, b: &Environment) -> Verdict {
    let steps = |environment: &Environment| {
        let records = environment.records();
        let mut steps: Vec<_> = records.iter().map(|r| (r.tick, r.who, r.what)).collect();
        steps.sort_unstable();
        steps
    };
    let (a, b) = (steps(a), steps(b));
    if a.is_empty() || a != b {
        let first = a.iter().zip(&b).find(|(a, b)| a != b);
        return Err(format!("The two games differ, first at {first:?}."));
    }
    Ok(())
}

/// The kernel refused or stopped, with this code and these details.
pub fn stopped<T>(
    result: Result<T, RuntimeError>,
    code: &str,
    at: Option<(Option<Slot>, u64)>,
    mentions: &[&str],
) -> Verdict {
    let Err(error) = result else {
        return Err(format!("The game went on, expected {code}."));
    };
    let place = at.map(|(slot, tick)| (slot, Some(Tick(tick))));
    let text = format!("{error} {:?} {:?}", error.system, error.cause);
    if error.code != code
        || place.is_some_and(|place| place != (error.slot, error.tick))
        || mentions.iter().any(|part| !text.contains(part))
        || error.hint.is_empty()
    {
        return Err(format!(
            "Expected {code} at {at:?} naming {mentions:?}, got {error:?}."
        ));
    }
    Ok(())
}
