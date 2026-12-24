use std::borrow::Borrow;
use std::collections::BTreeMap;

use eng_core::{Placement, RuntimeError, Slot, order};

use crate::{BrickManifest, Config, GameManifest, ManifestError, SystemOverride, Version};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedBrick {
    pub version: Version,
    pub config: Config,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSystem {
    pub brick: String,
    pub name: String,
    pub slot: Slot,
    /// The `brick/system` names it was told to follow in this slot. Its place
    /// in the plan can also come from the tie-break, which settles no conflict.
    pub after: Vec<String>,
}

/// A checked game selection. Only [`resolve`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    bricks: BTreeMap<String, PlannedBrick>,
    providers: BTreeMap<String, String>,
    systems: Vec<PlannedSystem>,
    /// The same systems as the game placed them, for linking.
    pub(crate) placements: Vec<Placement>,
}

impl Plan {
    pub fn bricks(&self) -> &BTreeMap<String, PlannedBrick> {
        &self.bricks
    }

    /// The selected brick behind each capability.
    pub fn providers(&self) -> &BTreeMap<String, String> {
        &self.providers
    }

    /// Every system in the order it runs, slot by slot.
    pub fn systems(&self) -> &[PlannedSystem] {
        &self.systems
    }
}

/// Checks a game's selection against the bricks available to it. Bricks the
/// game does not select are ignored. `launch` holds config by brick name.
pub fn resolve(
    game: &GameManifest,
    available: &[impl Borrow<BrickManifest>],
    launch: &BTreeMap<String, Config>,
) -> Result<Plan, ManifestError> {
    if let Some(brick) = launch
        .keys()
        .find(|name| !game.bricks().contains_key(*name))
    {
        return Err(ManifestError::config(
            None,
            format!("launch config names {brick}, which the game does not select"),
            "Select the brick in game.toml or remove its launch config.",
        ));
    }
    let available: Vec<_> = available.iter().map(Borrow::borrow).collect();
    let selected = select(game, &available)?;
    let mut bricks = BTreeMap::new();
    let mut providers = BTreeMap::<String, String>::new();
    let none = Config::new();
    for brick in &selected {
        let name = brick.name();
        let config = brick.merge_config(game, launch.get(name).unwrap_or(&none))?;
        let version = brick.version();
        bricks.insert(name.to_owned(), PlannedBrick { version, config });
        for capability in brick.provides() {
            if let Some(other) = providers.insert(capability.clone(), name.to_owned()) {
                return Err(mismatch(
                    game,
                    "brick.competing_providers",
                    format!("{other} and {name} both provide {capability}"),
                    "Select one provider for each capability.",
                ));
            }
        }
    }
    let (systems, placements) = arrange(game, &selected)?;
    Ok(Plan {
        bricks,
        providers,
        systems,
        placements,
    })
}

fn select<'a>(
    game: &GameManifest,
    available: &[&'a BrickManifest],
) -> Result<Vec<&'a BrickManifest>, ManifestError> {
    let find = |(name, wanted): (&String, &crate::GameBrick)| {
        let named = || {
            available
                .iter()
                .copied()
                .filter(move |brick| brick.name() == name)
        };
        let mut exact = named().filter(|brick| brick.version() == wanted.version);
        match (exact.next(), exact.next()) {
            (Some(brick), None) => Ok(brick),
            (Some(first), Some(second)) => Err(mismatch(
                game,
                "brick.registration_mismatch",
                format!(
                    "{name} {} is available twice, from {} and {}",
                    wanted.version,
                    first.file(),
                    second.file()
                ),
                "Keep one copy of the brick.",
            )),
            (None, _) => {
                let mut versions: Vec<_> = named().map(BrickManifest::version).collect();
                versions.sort_unstable();
                let found = match versions.as_slice() {
                    [] => "no version".to_owned(),
                    some => some
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                };
                Err(mismatch(
                    game,
                    "brick.registration_mismatch",
                    format!(
                        "{name} {} is selected, but {found} is available",
                        wanted.version
                    ),
                    "Link the selected brick and version, or change the selection.",
                ))
            }
        }
    };
    game.bricks().iter().map(find).collect()
}

/// Applies the game's phases and order, then lets the kernel's own rules check them.
fn arrange(
    game: &GameManifest,
    selected: &[&BrickManifest],
) -> Result<(Vec<PlannedSystem>, Vec<Placement>), ManifestError> {
    let mut placements = Vec::new();
    for brick in selected {
        let overrides = &game.bricks()[brick.name()].systems;
        if let Some(name) = overrides
            .keys()
            .find(|name| !brick.systems().contains_key(*name))
        {
            return Err(mismatch(
                game,
                "schedule.unknown_system",
                format!(
                    "bricks.{0}.systems.{name}: {0} has no system {name}",
                    brick.name()
                ),
                "Name a system the brick declares.",
            ));
        }
        for (name, system) in brick.systems() {
            let mut placement = Placement {
                brick: brick.name().to_owned(),
                name: name.clone(),
                slot: system.phase,
                after: system.after.clone(),
                after_bricks: Vec::new(),
            };
            if let Some(change) = overrides.get(name) {
                adjust(game, &mut placement, change)?;
            }
            placements.push(placement);
        }
    }
    let bricks = game.bricks().keys().cloned().collect();
    let order = order(&placements, &bricks).map_err(|error| explain(game, selected, error))?;
    let planned = |index: usize| {
        let Placement {
            brick, name, slot, ..
        } = &placements[index];
        let mut after: Vec<_> = order.after[index]
            .iter()
            .map(|other| placements[*other].full_name())
            .collect();
        after.sort_unstable();
        after.dedup();
        PlannedSystem {
            brick: brick.clone(),
            name: name.clone(),
            slot: *slot,
            after,
        }
    };
    let systems = order.sequence.iter().map(|index| planned(*index)).collect();
    Ok((systems, placements))
}

fn adjust(
    game: &GameManifest,
    placement: &mut Placement,
    change: &SystemOverride,
) -> Result<(), ManifestError> {
    if let Some(phase) = change.phase {
        if matches!(placement.slot, Slot::Startup | Slot::Draw) {
            return Err(ManifestError::config(
                Some(game.file()),
                format!(
                    "{} runs in {:?} and cannot move to a tick phase",
                    placement.full_name(),
                    placement.slot
                ),
                "Remove the phase. Only prepare, simulate and react can be exchanged.",
            ));
        }
        placement.slot = phase.into();
    }
    if let Some(after) = &change.after {
        placement.after.clone_from(after);
    }
    if let Some(after_bricks) = &change.after_bricks {
        placement.after_bricks.clone_from(after_bricks);
    }
    Ok(())
}

/// Restates a kernel order error in manifest terms. It points at the game when
/// the game adjusts that system, since the game can always correct the order.
fn explain(game: &GameManifest, selected: &[&BrickManifest], error: RuntimeError) -> ManifestError {
    let (brick, system) = error
        .system
        .as_deref()
        .and_then(|name| name.split_once('/'))
        .unwrap_or_default();
    let adjusted = game
        .bricks()
        .get(brick)
        .is_some_and(|brick| brick.systems.contains_key(system));
    let own = selected.iter().find(|other| other.name() == brick);
    let file = own
        .filter(|_| !adjusted)
        .map_or(game.file(), |own| own.file());
    let hint = match error.code {
        "schedule.unknown_system" => "Name a system of the same brick in after.",
        "schedule.unknown_brick" => "Select that brick or remove it from after_bricks.",
        "schedule.later_phase" => "Change one phase, or set after in game.toml.",
        "schedule.cycle" => "Set after or after_bricks in game.toml to remove one of the orders.",
        _ => error.hint,
    };
    ManifestError {
        code: error.code,
        message: error.message,
        hint,
        file: Some(file.into()),
        line: None,
    }
}

fn mismatch(
    game: &GameManifest,
    code: &'static str,
    message: String,
    hint: &'static str,
) -> ManifestError {
    ManifestError {
        code,
        ..ManifestError::manifest(game.file(), message, hint)
    }
}
