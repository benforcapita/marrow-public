use std::collections::BTreeSet;

use crate::ecs::adapter::system::Install;
use crate::{EventType, Phase, RuntimeError, Slot};

/// Where a system runs and what it must follow, without its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub brick: String,
    pub name: String,
    pub slot: Slot,
    /// Systems of the same brick.
    pub after: Vec<String>,
    pub after_bricks: Vec<String>,
}

impl Placement {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.brick, self.name)
    }

    fn error(&self, code: &'static str, message: String, hint: &'static str) -> RuntimeError {
        RuntimeError {
            slot: Some(self.slot),
            system: Some(self.full_name()),
            ..RuntimeError::new(code, message, hint)
        }
    }
}

/// A registered system. With `RuntimeBuilder::adjust`, the game can change its
/// order or move it between tick phases. Startup and draw systems keep their slots.
pub struct Registration {
    pub(crate) placement: Placement,
    install: Install,
}

impl Registration {
    pub(crate) fn new(slot: Slot, brick: String, name: String, install: Install) -> Self {
        Self {
            placement: Placement {
                brick,
                name,
                slot,
                after: Vec::new(),
                after_bricks: Vec::new(),
            },
            install,
        }
    }

    pub fn placement(&self) -> &Placement {
        &self.placement
    }

    /// The events its system asks to read.
    pub fn receives(&self) -> &[EventType] {
        &self.install.receives
    }

    /// The events its system asks to send.
    pub fn sends(&self) -> &[EventType] {
        &self.install.sends
    }

    /// Run in this phase instead.
    pub fn phase(&mut self, phase: Phase) -> &mut Self {
        self.placement.slot = phase.into();
        self
    }

    /// Run after a system of the same brick.
    pub fn after(&mut self, system: impl Into<String>) -> &mut Self {
        self.placement.after.push(system.into());
        self
    }

    /// Run after everything an imported brick does in the same phase.
    pub fn after_brick(&mut self, brick: impl Into<String>) -> &mut Self {
        self.placement.after_bricks.push(brick.into());
        self
    }

    /// Forget the order set so far, such as the one a brick recommends.
    pub fn unordered(&mut self) -> &mut Self {
        self.placement.after.clear();
        self.placement.after_bricks.clear();
        self
    }
}

/// What a brick may recommend about a system it registers: which of the brick's
/// own systems it follows. The game decides everything else, because the phase
/// is fixed by the registration method the brick chose and a brick knows no
/// other brick.
pub struct Recommended<'a> {
    pub(crate) registration: &'a mut Registration,
}

impl Recommended<'_> {
    /// Run after a system of the same brick.
    pub fn after(&mut self, system: impl Into<String>) -> &mut Self {
        self.registration.after(system);
        self
    }
}

pub(crate) struct Planned {
    pub name: String,
    pub after: Vec<usize>,
    pub install: Install,
}

/// The systems of one slot, in the order they run. `after` holds positions in the
/// slot and only the orders someone asked for, so conflicts can be checked against it.
pub(crate) type Plan = Vec<Planned>;

/// Checks names and order, then splits the systems by slot.
pub(crate) fn plan(
    systems: Vec<Registration>,
    bricks: &BTreeSet<String>,
) -> Result<[Plan; 5], RuntimeError> {
    // A brick must never hear itself: an event it sends could come back as its
    // only memory. Entity round-trips are the game's own wiring and legitimate.
    for system in &systems {
        for received in system.receives() {
            let sender = systems.iter().find(|other| {
                other.placement.brick == system.placement.brick && other.sends().contains(received)
            });
            if let Some(sender) = sender {
                let message = format!(
                    "{} reads {}, which {} sends.",
                    system.placement.full_name(),
                    received.name(),
                    sender.placement.full_name(),
                );
                let hint =
                    "A brick cannot receive an event it sends. Let an entity carry the value.";
                return Err(system
                    .placement
                    .error("brick.sends_to_itself", message, hint));
            }
        }
    }
    let (placements, mut installs): (Vec<_>, Vec<_>) = systems
        .into_iter()
        .map(|system| (system.placement, Some(system.install)))
        .unzip();
    let Order { after, sequence } = order(&placements, bricks)?;
    let mut plans: [Plan; 5] = Default::default();
    let mut position = vec![0; placements.len()];
    for index in sequence {
        let system = &placements[index];
        let plan = &mut plans[system.slot as usize];
        position[index] = plan.len();
        // Everything it follows is already placed, because it comes earlier.
        let after = after[index].iter().map(|other| position[*other]).collect();
        plan.extend(installs[index].take().map(|install| Planned {
            name: system.full_name(),
            after,
            install,
        }));
    }
    Ok(plans)
}

/// A checked order. Both lists hold positions in the systems given to [`order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// What each system must follow in its own slot. Check data conflicts
    /// against these, never against `sequence`.
    pub after: Vec<Vec<usize>>,
    /// Every system by slot, with free choices settled by brick then system name.
    pub sequence: Vec<usize>,
}

/// Checks names, phases and cycles without needing the systems themselves.
pub fn order(systems: &[Placement], bricks: &BTreeSet<String>) -> Result<Order, RuntimeError> {
    let after = systems
        .iter()
        .enumerate()
        .map(|(index, system)| earlier(index, system, systems, bricks))
        .collect::<Result<Vec<_>, _>>()?;
    let mut waiting: Vec<_> = (0..systems.len()).collect();
    let mut done = vec![false; systems.len()];
    let mut sequence = Vec::with_capacity(systems.len());
    while !waiting.is_empty() {
        let ready = waiting
            .iter()
            .enumerate()
            .filter(|(_, index)| after[**index].iter().all(|other| done[*other]))
            .min_by_key(|(_, index)| {
                let system = &systems[**index];
                (system.slot, &system.brick, &system.name)
            })
            .map(|(position, _)| position);
        let Some(ready) = ready else {
            let names: Vec<_> = waiting.iter().map(|i| systems[*i].full_name()).collect();
            let message = format!("These systems wait for each other: {}.", names.join(", "));
            let hint = "Remove one after() or after_brick() between them.";
            return Err(systems[waiting[0]].error("schedule.cycle", message, hint));
        };
        let index = waiting.remove(ready);
        done[index] = true;
        sequence.push(index);
    }
    Ok(Order { after, sequence })
}

/// The systems in the same slot that must run before this one.
fn earlier(
    index: usize,
    system: &Placement,
    systems: &[Placement],
    bricks: &BTreeSet<String>,
) -> Result<Vec<usize>, RuntimeError> {
    let name = system.full_name();
    let same = |other: &Placement, name: &str| other.brick == system.brick && other.name == name;
    if systems[..index]
        .iter()
        .any(|other| same(other, &system.name))
    {
        let message = format!("Two systems are called {name}.");
        return Err(system.error("schedule.duplicate_system", message, "Rename one."));
    }
    let mut earlier = Vec::new();
    for wanted in &system.after {
        let Some(found) = systems.iter().position(|other| same(other, wanted)) else {
            let message = format!("{name} runs after {wanted}, which does not exist.");
            let hint = "Name a system of the same brick, or use after_brick().";
            return Err(system.error("schedule.unknown_system", message, hint));
        };
        if systems[found].slot > system.slot {
            let message = format!(
                "{name} runs after {wanted}, but {wanted} is in {:?}, which comes later.",
                systems[found].slot
            );
            let hint = "Change one phase, or drop the order with unordered().";
            return Err(system.error("schedule.later_phase", message, hint));
        }
        if systems[found].slot == system.slot {
            earlier.push(found);
        }
    }
    for wanted in &system.after_bricks {
        if !bricks.contains(wanted) {
            let message = format!("{name} runs after brick {wanted}, which is not imported.");
            let hint = "Import the brick, or drop the order with unordered().";
            return Err(system.error("schedule.unknown_brick", message, hint));
        }
        let members = systems
            .iter()
            .enumerate()
            .filter(|(_, other)| other.slot == system.slot && &other.brick == wanted);
        earlier.extend(members.map(|(index, _)| index));
    }
    Ok(earlier)
}
