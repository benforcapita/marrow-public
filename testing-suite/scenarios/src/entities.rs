//! The entities of the test game. Each holds its own values, subscribes to what
//! the bricks announce and changes nothing but itself.

use eng_brick::LinkedGame;
use eng_core::{Entity, Kind, Me, SystemError, event};
use testing_checker::{self as checker, Here, Roll};
use testing_collision::{self as collision, Body, Hit, Locate};
use testing_environment::{Environment, Event as Label, What};
use testing_screen::{self as screen, Mark, Refresh, Show};
use testing_spawner::{self as spawner, Due};
use testing_weapon::{self as weapon, Fired, Fly};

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
        .on(Board::count);
    });
}
