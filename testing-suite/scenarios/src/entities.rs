//! The entities of the test game. Each holds its own values, subscribes to what
//! the bricks announce and changes nothing but itself.

use std::collections::BTreeMap;

use eng_brick::LinkedGame;
use eng_core::{Entity, InspectValue, Kind, Me, SystemError, event};
use testing_checker::{self as checker, Census, Counted, Here, Roll};
use testing_collision::{self as collision, Body, Hit, Locate};
use testing_environment::{Environment, Event as Label, What};
use testing_screen::{self as screen, Mark, Refresh, Show};
use testing_spawner::{self as spawner, Cast, Casted, Due};
use testing_weapon::{self as weapon, Aim, Aimed, Fired, Fly};

/// How far a bullet flies before it leaves.
const RANGE: u64 = 35;

event!(
    /// An enemy tells itself what is left of its health, and acts on that next tick.
    Hurt for enemy { enemy: Entity, left: i64 }
);

event!(Died { entity: Entity });

type Outcome = Result<(), SystemError>;

struct Enemy {
    place: u64,
    health: i64,
    log: Environment,
}

impl Enemy {
    fn locate(&mut self, _: &Locate, me: &mut Me) -> Outcome {
        me.send(Body {
            entity: me.id(),
            place: self.place,
            bullet: false,
        });
        Ok(())
    }

    fn show(&mut self, _: &Refresh, me: &mut Me) -> Outcome {
        me.send(Show {
            place: self.place,
            shape: "E".into(),
        });
        Ok(())
    }

    fn hit(&mut self, _: &Hit, me: &mut Me) -> Outcome {
        self.health -= 1;
        for what in [
            What::Handled(Label::Hit),
            What::Sent(Label::Hurt),
            What::Sent(Label::Mark),
        ] {
            self.log.note(me.tick(), "enemy", what, Some(me.id()));
        }
        me.send(Mark {});
        me.send(Hurt {
            enemy: me.id(),
            left: self.health,
        });
        Ok(())
    }

    fn hurt(&mut self, hurt: &Hurt, me: &mut Me) -> Outcome {
        let note = |what| self.log.note(me.tick(), "enemy", what, Some(me.id()));
        note(What::Handled(Label::Hurt));
        if hurt.left == 0 {
            note(What::Sent(Label::Died));
            note(What::Left);
            me.send(Died { entity: me.id() });
            me.leave();
        }
        Ok(())
    }
}

struct Bullet {
    place: u64,
    log: Environment,
}

impl Bullet {
    fn fly(&mut self, _: &Fly, me: &mut Me) -> Outcome {
        self.place += 1;
        if self.place >= RANGE {
            self.leave(me);
        }
        Ok(())
    }

    fn locate(&mut self, _: &Locate, me: &mut Me) -> Outcome {
        me.send(Body {
            entity: me.id(),
            place: self.place,
            bullet: true,
        });
        Ok(())
    }

    fn show(&mut self, _: &Refresh, me: &mut Me) -> Outcome {
        me.send(Show {
            place: self.place,
            shape: ">".into(),
        });
        Ok(())
    }

    fn hit(&mut self, _: &Hit, me: &mut Me) -> Outcome {
        let what = What::Handled(Label::Hit);
        self.log.note(me.tick(), "bullet", what, Some(me.id()));
        self.leave(me);
        Ok(())
    }

    fn leave(&self, me: &mut Me) {
        self.log
            .note(me.tick(), "bullet", What::Left, Some(me.id()));
        me.leave();
    }
}

/// The game's settings: which targets and shots exist, and how many entities
/// the game started with. The bricks ask with events; the director answers and
/// consumes what it dealt out. It counts itself in `souls`.
struct Director {
    /// A tick, a place and health each.
    targets: Vec<(u64, u64, i64)>,
    /// A tick and a number of bullets each.
    shots: Vec<(u64, u64)>,
    souls: u64,
}

impl Director {
    fn cast(&mut self, _: &Cast, me: &mut Me) -> Outcome {
        let targets = std::mem::take(&mut self.targets);
        for (tick, place, health) in targets {
            if tick == me.tick().0 {
                me.send(Casted { place, health });
            } else {
                self.targets.push((tick, place, health));
            }
        }
        Ok(())
    }

    fn aim(&mut self, _: &Aim, me: &mut Me) -> Outcome {
        let shots = std::mem::take(&mut self.shots);
        for (tick, bullets) in shots {
            if tick == me.tick().0 {
                me.send(Aimed { bullets });
            } else {
                self.shots.push((tick, bullets));
            }
        }
        Ok(())
    }

    fn census(&mut self, _: &Census, me: &mut Me) -> Outcome {
        me.send(Counted { souls: self.souls });
        Ok(())
    }
}

struct Board {
    score: u64,
    log: Environment,
}

impl Board {
    fn count(&mut self, died: &Died, me: &mut Me) -> Outcome {
        self.score += 1;
        for what in [What::Handled(Label::Died), What::Score(self.score)] {
            self.log.note(me.tick(), "board", what, Some(died.entity));
        }
        Ok(())
    }
}

/// Every entity answers the checker, before anything can make it leave.
fn answer<V: Send + Sync + 'static>(kind: &mut Kind<V>) {
    kind.uses(checker::NAME).on(|_: &mut V, _: &Roll, me| {
        me.send(Here { entity: me.id() });
        Ok(())
    });
}

pub fn define(game: &mut LinkedGame, environment: &Environment) {
    game.entity("director", |kind| {
        answer(kind);
        kind.uses(spawner::NAME)
            .uses(weapon::NAME)
            .at_start(Director {
                targets: vec![(2, 10, 2), (2, 15, 2), (2, 20, 2)],
                shots: vec![
                    (3, 2),
                    (4, 1),
                    (5, 1),
                    (8, 2),
                    (9, 1),
                    (10, 1),
                    (13, 2),
                    (14, 1),
                    (15, 1),
                    (31, 1),
                ],
                souls: 2,
            })
            .on(Director::cast)
            .on(Director::aim)
            .on(Director::census);
    });
    let log = *environment;
    game.entity("enemy", |kind| {
        answer(kind);
        kind.uses(spawner::NAME)
            .uses(collision::NAME)
            .uses(screen::NAME)
            .create_on(move |due: &Due| Enemy {
                place: due.place,
                health: due.health,
                log,
            })
            .inspect_with(|enemy| {
                BTreeMap::from([
                    ("health".into(), InspectValue::I64(enemy.health)),
                    ("place".into(), InspectValue::U64(enemy.place)),
                ])
            })
            .on(Enemy::locate)
            .on(Enemy::show)
            .on(Enemy::hit)
            .on(Enemy::hurt);
    });
    let log = *environment;
    game.entity("bullet", |kind| {
        answer(kind);
        kind.uses(weapon::NAME)
            .uses(collision::NAME)
            .uses(screen::NAME)
            .create_on(move |_: &Fired| Bullet { place: 0, log })
            .on(Bullet::fly)
            .on(Bullet::locate)
            .on(Bullet::show)
            .on(Bullet::hit);
    });
    game.entity("board", |kind| {
        answer(kind);
        kind.at_start(Board {
            score: 0,
            log: *environment,
        })
        .inspect_with(|board| BTreeMap::from([("score".into(), InspectValue::U64(board.score))]))
        .on(Board::count);
    });
}
