//! `murka run --input FILE`: scripted touches and keys for `--headless` and `--screenshot`
//! runs (`docs/ARCHITECTURE.md` §14). One action per line, `#` starts a comment:
//!
//! ```text
//! <frame> down X Y [FINGER]     a finger goes down (FINGER: pointer id, default 0)
//! <frame> move X Y [FINGER]
//! <frame> up X Y [FINGER]
//! <frame> tap X Y [FINGER]      down in this frame, up in the next one
//! <frame> cancel                every finger lifts (the system took the gesture)
//! <frame> key NAME              a key goes down: back, left, right, up, down, space, ...
//! ```
//!
//! Frames count from 1; the actions of frame N are given to the game right before frame N
//! runs. X and Y are game coordinates of the screen (origin at the center, y up, game
//! pixels: where `fixed` objects are, and the world while the camera is at rest), so a
//! file works with any `--size`.

use murka_core::{Game, PointerId, TouchPhase};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Touch {
        phase: TouchPhase,
        finger: PointerId,
        x: f64,
        y: f64,
    },
    Key(String),
}

/// The parsed file: actions with their frame, in file order within a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputScript {
    actions: Vec<(u64, Action)>,
}

impl InputScript {
    pub fn parse(text: &str) -> Result<InputScript, String> {
        let mut actions = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let at = |e: String| format!("line {}: {e}", n + 1);
            let words: Vec<&str> = line.split_whitespace().collect();
            let frame: u64 =
                words[0].parse().ok().filter(|&f| f >= 1).ok_or_else(|| {
                    at(format!("'{}' is not a frame number (1 or more)", words[0]))
                })?;
            let verb = words
                .get(1)
                .ok_or_else(|| at("an action is missing after the frame".to_owned()))?;
            let args = &words[2..];
            match *verb {
                "down" | "move" | "up" | "tap" => {
                    let (x, y, finger) = touch_args(args).map_err(at)?;
                    let touch = |phase| Action::Touch {
                        phase,
                        finger,
                        x,
                        y,
                    };
                    match *verb {
                        "down" => actions.push((frame, touch(TouchPhase::Down))),
                        "move" => actions.push((frame, touch(TouchPhase::Move))),
                        "up" => actions.push((frame, touch(TouchPhase::Up))),
                        _ => {
                            actions.push((frame, touch(TouchPhase::Down)));
                            let up = frame
                                .checked_add(1)
                                .ok_or_else(|| at("frame number is too large".to_owned()))?;
                            actions.push((up, touch(TouchPhase::Up)));
                        }
                    }
                }
                "cancel" if args.is_empty() => actions.push((
                    frame,
                    Action::Touch {
                        phase: TouchPhase::Cancel,
                        finger: 0,
                        x: 0.0,
                        y: 0.0,
                    },
                )),
                "key" if args.len() == 1 => actions.push((frame, Action::Key(args[0].to_owned()))),
                "cancel" => return Err(at("'cancel' takes nothing more".to_owned())),
                "key" => return Err(at("'key' needs one key name, like 'key back'".to_owned())),
                other => {
                    return Err(at(format!(
                        "unknown action '{other}' (down, move, up, tap, cancel, key)"
                    )));
                }
            }
        }
        // Stable: actions of one frame keep the file order.
        actions.sort_by_key(|(frame, _)| *frame);
        Ok(InputScript { actions })
    }

    /// The actions of `frame`, in order.
    pub fn actions(&self, frame: u64) -> impl Iterator<Item = &Action> {
        self.actions
            .iter()
            .filter(move |(f, _)| *f == frame)
            .map(|(_, a)| a)
    }

    /// Gives the actions of `frame` to the game (before that frame runs).
    pub fn apply(&self, frame: u64, game: &mut Game) {
        for action in self.actions(frame) {
            match action {
                Action::Touch {
                    phase,
                    finger,
                    x,
                    y,
                } => game.touch_at(*phase, *finger, *x, *y),
                Action::Key(name) => game.key(name),
            }
        }
    }
}

fn touch_args(args: &[&str]) -> Result<(f64, f64, PointerId), String> {
    let number = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("'{s}' is not a number"))
    };
    match args {
        [x, y] => Ok((number(x)?, number(y)?, 0)),
        [x, y, f] => {
            let finger = f
                .parse::<PointerId>()
                .ok()
                .filter(|&f| f >= 0)
                .ok_or_else(|| format!("'{f}' is not a finger number (0 or more)"))?;
            Ok((number(x)?, number(y)?, finger))
        }
        _ => Err("a touch needs X Y and maybe a finger number, like 'down -300 -100'".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_actions_by_frame() {
        let s = InputScript::parse(
            "# hold the left button\n1 down -300 -100\n\n11 up -300 -100   # lift\n\
             5 tap 10.5 -2 1\n3 key back\n2 cancel\n",
        )
        .unwrap();
        let touch = |phase, finger, x, y| Action::Touch {
            phase,
            finger,
            x,
            y,
        };
        assert_eq!(
            s.actions(1).collect::<Vec<_>>(),
            [&touch(TouchPhase::Down, 0, -300.0, -100.0)]
        );
        assert_eq!(
            s.actions(5).collect::<Vec<_>>(),
            [&touch(TouchPhase::Down, 1, 10.5, -2.0)]
        );
        assert_eq!(
            s.actions(6).collect::<Vec<_>>(),
            [&touch(TouchPhase::Up, 1, 10.5, -2.0)]
        );
        assert_eq!(
            s.actions(3).collect::<Vec<_>>(),
            [&Action::Key("back".to_owned())]
        );
        assert_eq!(s.actions(2).count(), 1);
        assert_eq!(s.actions(4).count(), 0);
    }

    #[test]
    fn reports_bad_lines() {
        for (text, needle) in [
            ("0 down 1 2", "line 1: '0' is not a frame number"),
            ("x down 1 2", "is not a frame number"),
            ("1", "an action is missing"),
            ("1 jump", "unknown action 'jump'"),
            ("1 down 1", "a touch needs X Y"),
            ("1 down 1 nan", "'nan' is not a number"),
            ("1 down 1 2 -1", "not a finger number"),
            ("1 key", "'key' needs one key name"),
            ("\n1 cancel 5", "line 2: 'cancel' takes nothing more"),
        ] {
            let e = InputScript::parse(text).unwrap_err();
            assert!(e.contains(needle), "{text}: {e}");
        }
    }
}
