//! `walk`: the level of `flat` with a hero that keys move. D and A walk, Space
//! jumps, a click leaves a mark in the picture, and R moves walking right from D to
//! F and back.

use std::collections::BTreeMap;

use eng_brick::LinkedGame;
use eng_core::{Entity, InspectValue, Me, SystemError, event};
use input::{Action, Bind, Pointer};
use render_retro::{self as renderer, DrawSprite, DrawText, Focus};

use crate::retro::{FLOOR, HEIGHT, WHITE, WIDTH, scenery};

type Outcome = Result<(), SystemError>;

/// How fast she leaves the ground, and what each tick takes from it.
const JUMP: f32 = 3.0;
const FALL: f32 = 0.25;
const MARK: u64 = 0xB13E_53FF;

event!(
    /// The hero tells herself that a tick passed.
    Fall for hero { hero: Entity }
);

/// Which key means what. It says so on every tick, because the brick forgets.
struct Controls {
    right: String,
}

impl Controls {
    fn swap(&mut self, action: &Action, _: &mut Me) -> Outcome {
        if action.action == "swap" && action.pressed && action.changed {
            let other = if self.right == "KeyD" { "KeyF" } else { "KeyD" };
            self.right = other.into();
        }
        Ok(())
    }

    fn bind(&self, me: &mut Me) -> Outcome {
        for (key, action) in [
            (self.right.as_str(), "right"),
            ("KeyA", "left"),
            ("Space", "jump"),
            ("KeyR", "swap"),
            ("MouseLeft", "mark"),
        ] {
            me.send(Bind {
                key: key.into(),
                action: action.into(),
            });
        }
        Ok(())
    }
}

struct Hero {
    x: f32,
    y: f32,
    rise: f32,
}

impl Hero {
    fn act(&mut self, action: &Action, _: &mut Me) -> Outcome {
        match action.action.as_str() {
            "right" if action.pressed => self.x += 1.0,
            "left" if action.pressed => self.x -= 1.0,
            "jump" if action.pressed && action.changed && self.y == FLOOR => self.rise = JUMP,
            _ => {}
        }
        Ok(())
    }

    fn fall(&mut self, _: &Fall, _: &mut Me) -> Outcome {
        self.y += self.rise;
        self.rise -= FALL;
        if self.y <= FLOOR {
            (self.y, self.rise) = (FLOOR, 0.0);
        }
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(Fall { hero: me.id() });
        me.send(Focus {
            x: self.x,
            y: FLOOR,
            z: 0.0,
        });
        me.send(DrawSprite {
            sprite: "hero/walk".into(),
            frame: (self.x as i64).div_euclid(8).rem_euclid(2) as u64,
            x: self.x,
            y: self.y,
            z: 0.0,
            layer: 1,
            flip: false,
            tint: WHITE,
        });
        Ok(())
    }
}

/// Follows the pointer, and stays in the picture where the player clicked.
#[derive(Default)]
struct Mark {
    pointer: (i64, i64),
    place: Option<(i64, i64)>,
}

impl Mark {
    /// The renderer enlarges the picture by the largest whole number that fits, at
    /// least 1, and centers it in the window.
    fn follow(&mut self, at: &Pointer, _: &mut Me) -> Outcome {
        // An agent can send any number, and no window is wider than this.
        let (width, height) = (at.width.min(1 << 32), at.height.min(1 << 32));
        let scale = (width / WIDTH).min(height / HEIGHT).max(1) as i64;
        let inside = |at: f32, window: u64, picture: u64| {
            let start = (window as i64 - picture as i64 * scale).div_euclid(2);
            (at.floor() as i64).saturating_sub(start).div_euclid(scale)
        };
        self.pointer = (inside(at.x, width, WIDTH), inside(at.y, height, HEIGHT));
        Ok(())
    }

    fn act(&mut self, action: &Action, _: &mut Me) -> Outcome {
        let (x, y) = self.pointer;
        let inside = (0..WIDTH as i64).contains(&x) && (0..HEIGHT as i64).contains(&y);
        if action.action == "mark" && action.pressed && action.changed && inside {
            self.place = Some(self.pointer);
        }
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        if let Some((x, y)) = self.place {
            // The font of `flat` has no `#` and shows a block for it.
            me.send(DrawText {
                font: "small".into(),
                text: "#".into(),
                x,
                y,
                layer: 0,
                color: MARK,
            });
        }
        Ok(())
    }
}

pub(crate) fn define(game: &mut LinkedGame) {
    scenery(game);
    game.entity("controls", |kind| {
        let right = "KeyD".into();
        kind.uses(input::NAME)
            .at_start(Controls { right })
            .inspect_with(|own| {
                BTreeMap::from([("right".into(), InspectValue::String(own.right.clone()))])
            })
            .on(Controls::swap)
            .every_tick(Controls::bind);
    });
    game.entity("hero", |kind| {
        kind.uses(input::NAME)
            .uses(renderer::NAME)
            .at_start(Hero {
                x: 200.0,
                y: FLOOR,
                rise: 0.0,
            })
            .inspect_with(|hero| {
                let values = [("x", hero.x), ("y", hero.y), ("rise", hero.rise)];
                values
                    .map(|(name, value)| (name.into(), InspectValue::F32(value)))
                    .into()
            })
            .on(Hero::act)
            .on(Hero::fall)
            .every_tick(Hero::show);
    });
    game.entity("mark", |kind| {
        kind.uses(input::NAME)
            .uses(renderer::NAME)
            .at_start(Mark::default())
            .inspect_with(|mark| {
                let (x, y) = mark.place.unzip();
                let value =
                    |value: Option<i64>| value.map_or(InspectValue::Null, InspectValue::I64);
                let (pointer_x, pointer_y) = mark.pointer;
                BTreeMap::from([
                    ("x".into(), value(x)),
                    ("y".into(), value(y)),
                    ("pointer_x".into(), InspectValue::I64(pointer_x)),
                    ("pointer_y".into(), InspectValue::I64(pointer_y)),
                ])
            })
            // The click of a tick ago comes before the pointer of this one.
            .on(Mark::act)
            .on(Mark::follow)
            .every_tick(Mark::show);
    });
}
