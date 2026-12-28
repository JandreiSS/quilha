//! Recorded input, as text: one line per run of equal steps.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use glam::Vec2;
use ron::error::SpannedError;
use ron::value::RawValue;
use serde::Deserialize;
use thiserror::Error;

use crate::{Action, Input};

const VERSION: u32 = 1;
/// Close to five hours at 60 steps per second.
const MAX_STEPS: u64 = 1 << 20;

/// What is wrong with a script, and where.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}:{line}: {problem}", file.display())]
pub struct ScriptError {
    pub file: PathBuf,
    /// Counted from 1.
    pub line: usize,
    pub problem: String,
}

/// Equal steps in a row, as written.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename = "Step", deny_unknown_fields, default)]
struct Run {
    count: u32,
    /// Down during all of them.
    hold: Vec<Action>,
    /// Going down in the first one.
    press: Vec<Action>,
    /// Pixels per step.
    look: [f32; 2],
    cursor: Option<[f32; 2]>,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            count: 1,
            hold: Vec::new(),
            press: Vec::new(),
            look: [0.0; 2],
            cursor: None,
        }
    }
}

impl Run {
    /// Whether `next`, a single step, is one more of these. Numbers are compared
    /// by their bits, so that writing them back changes nothing.
    fn continues_with(&self, next: &Self) -> bool {
        let bits = |run: &Self| {
            let cursor = run.cursor.map(|at| at.map(f32::to_bits));
            (run.look.map(f32::to_bits), cursor)
        };
        next.press.is_empty() && self.hold == next.hold && bits(self) == bits(next)
    }

    fn input(&self, first: bool) -> Input {
        let mut input = Input::default().with_look(Vec2::from_array(self.look));
        for &action in &self.hold {
            input = input.with_held(action);
        }
        for &action in self.press.iter().filter(|_| first) {
            input = input.with_pressed(action);
        }
        match self.cursor {
            Some(at) => input.with_cursor(Vec2::from_array(at)),
            None => input,
        }
    }
}

// The names are what ron shows in messages.
#[derive(Deserialize)]
#[serde(rename = "Script")]
struct Header<'a> {
    #[serde(borrow)]
    version: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(rename = "Script", deny_unknown_fields)]
struct File<'a> {
    #[serde(rename = "version")]
    _version: u32,
    #[serde(borrow)]
    steps: Vec<&'a RawValue>,
}

/// The inputs of a run, step by step, to play it again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputScript {
    runs: Vec<Run>,
    steps: u64,
}

impl InputScript {
    /// Reads a script. `file` only names it in errors.
    pub fn from_ron(text: &str, file: &Path) -> Result<Self, ScriptError> {
        // ron rejects a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let fail = |line: usize, problem: String| ScriptError {
            file: file.to_owned(),
            line,
            problem,
        };
        // The line of a slice of the text.
        let line_of = |piece: &str| {
            let offset = piece.as_ptr() as usize - text.as_ptr() as usize;
            text[..offset].matches('\n').count() + 1
        };
        // A RON error counts its lines from the start of the slice it read.
        let ron_fail = |piece: &str, error: SpannedError| {
            let line = line_of(piece) + error.span.start.line - 1;
            let fix = "Fix the script; a step is like (count: 30, hold: [Forward])";
            fail(line, format!("{}. {fix}", error.code))
        };
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);

        let header: Header = options.from_str(text).map_err(|e| ron_fail(text, e))?;
        let version = header.version.trim().get_ron();
        let found: u32 = options
            .from_str(version)
            .map_err(|e| ron_fail(version, e))?;
        if found != VERSION {
            return Err(fail(
                line_of(version),
                format!("script version {found} is not supported. Write version: {VERSION}"),
            ));
        }
        let parsed: File = options.from_str(text).map_err(|e| ron_fail(text, e))?;

        let mut script = Self::default();
        for raw in parsed.steps {
            let piece = raw.trim().get_ron();
            let mut run: Run = options.from_str(piece).map_err(|e| ron_fail(piece, e))?;
            let numbers = run.look.iter().chain(run.cursor.iter().flatten());
            if !numbers.into_iter().all(|number| number.is_finite()) {
                let problem = "look and cursor must be finite. Write an ordinary number";
                return Err(fail(line_of(piece), problem.to_owned()));
            }
            if run.count == 0 {
                let problem = "count must be at least 1. Remove the step or raise it";
                return Err(fail(line_of(piece), problem.to_owned()));
            }
            run.hold = distinct(&run.hold);
            run.press = distinct(&run.press);
            script.steps += u64::from(run.count);
            if script.steps > MAX_STEPS {
                let problem = format!("more than {MAX_STEPS} steps. Lower a count");
                return Err(fail(line_of(piece), problem));
            }
            script.runs.push(run);
        }
        Ok(script)
    }

    pub fn to_ron(&self) -> String {
        let mut text = format!("(\n    version: {VERSION},\n    steps: [\n");
        for run in &self.runs {
            let mut fields = Vec::new();
            if run.count != 1 {
                fields.push(format!("count: {}", run.count));
            }
            for (name, actions) in [("hold", &run.hold), ("press", &run.press)] {
                if !actions.is_empty() {
                    let names: Vec<_> = actions.iter().map(|a| format!("{a:?}")).collect();
                    fields.push(format!("{name}: [{}]", names.join(", ")));
                }
            }
            // `{:?}` keeps every digit of a float, and the sign of zero.
            if run.look.map(f32::to_bits) != [0; 2] {
                let [x, y] = run.look;
                fields.push(format!("look: ({x:?}, {y:?})"));
            }
            if let Some([x, y]) = run.cursor {
                fields.push(format!("cursor: ({x:?}, {y:?})"));
            }
            // Writing to a String cannot fail.
            let _ = writeln!(text, "        ({}),", fields.join(", "));
        }
        text.push_str("    ],\n)\n");
        text
    }

    /// Adds the input of one more step. Steps beyond the limit of a script are
    /// dropped, with one warning.
    pub fn push(&mut self, input: &Input) {
        if self.steps >= MAX_STEPS {
            if self.steps == MAX_STEPS {
                tracing::warn!(
                    "the recording stopped at {MAX_STEPS} steps, the most a script holds. \
                     Record a shorter run"
                );
                // Past the limit only to say it once.
                self.steps += 1;
            }
            return;
        }
        self.steps += 1;
        let actions = |is: fn(&Input, Action) -> bool| {
            Action::ALL
                .into_iter()
                .filter(|&action| is(input, action))
                .collect()
        };
        let next = Run {
            count: 1,
            hold: actions(Input::held),
            press: actions(Input::pressed),
            look: input.look_delta().to_array(),
            cursor: input.cursor().map(|at| at.to_array()),
        };
        match self.runs.last_mut() {
            Some(last) if last.continues_with(&next) => last.count += 1,
            _ => self.runs.push(next),
        }
    }

    /// How many steps it has. Does not go through them.
    pub fn len(&self) -> usize {
        // `push` counts one past the limit to warn only once.
        self.steps.min(MAX_STEPS) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.steps == 0
    }

    /// One input per step.
    pub fn inputs(&self) -> impl Iterator<Item = Input> + '_ {
        self.runs
            .iter()
            .flat_map(|run| (0..run.count).map(|step| run.input(step == 0)))
    }
}

/// Without the repeated ones, which mean nothing and would cost time in every
/// step.
fn distinct(actions: &[Action]) -> Vec<Action> {
    let mut once = Vec::new();
    for &action in actions {
        if !once.contains(&action) {
            once.push(action);
        }
    }
    once
}

#[cfg(test)]
mod tests {
    use winit::event::ElementState::{Pressed, Released};
    use winit::keyboard::{KeyCode, PhysicalKey};

    use super::*;

    fn read(text: &str) -> Result<InputScript, ScriptError> {
        InputScript::from_ron(text, "tour.ron".as_ref())
    }

    /// Everything a game can ask an input.
    fn seen(input: &Input) -> (Vec<(bool, bool)>, Vec2, Option<Vec2>) {
        let actions = Action::ALL
            .into_iter()
            .map(|action| (input.is_down(action), input.pressed(action)))
            .collect();
        (actions, input.look_delta(), input.cursor())
    }

    #[test]
    fn steps_repeat_hold_and_press_only_once() {
        let script = read(
            "(\n version: 1,\n steps: [\n (count: 3, hold: [Forward], press: [Jump]),\n \
             // a comment\n (press: [Interact]),\n (count: 2, look: (15.0, 0.0)),\n \
             (press: [Click], cursor: (0.0, 40.0)),\n (),\n ],\n)",
        )
        .unwrap();
        let inputs: Vec<_> = script.inputs().collect();
        assert_eq!(inputs.len(), 8);
        let flags = |action| {
            let of = |input: &Input| (input.is_down(action), input.pressed(action));
            inputs.iter().map(of).collect::<Vec<_>>()
        };
        let (no, held, pressed) = ((false, false), (true, false), (true, true));
        assert_eq!(flags(Action::Forward)[..4], [held, held, held, no]);
        assert_eq!(flags(Action::Jump)[..3], [pressed, no, no]);
        assert_eq!(flags(Action::Interact)[3], pressed);
        assert_eq!(inputs[4].look_delta(), Vec2::new(15.0, 0.0));
        assert_eq!(inputs[5].look_delta(), Vec2::new(15.0, 0.0));
        assert_eq!(inputs[6].cursor(), Some(Vec2::new(0.0, 40.0)));
        assert_eq!(inputs[7], Input::default());
    }

    #[test]
    fn repeated_actions_are_read_once_and_the_length_needs_no_walk() {
        let many = |action: &str| [action; 1000].join(", ");
        let script = read(&format!(
            "(version: 1, steps: [(count: 1000000, hold: [Jump, {}], press: [{}]), ()])",
            many("Forward"),
            many("Interact"),
        ))
        .unwrap();
        assert_eq!(script.runs[0].hold, [Action::Jump, Action::Forward]);
        assert_eq!(script.runs[0].press, [Action::Interact]);
        assert_eq!(script.len(), 1_000_001);
        let first = Input::default()
            .with_held(Action::Jump)
            .with_held(Action::Forward)
            .with_pressed(Action::Interact);
        assert_eq!(seen(&script.inputs().next().unwrap()), seen(&first));

        assert!(!script.is_empty() && InputScript::default().is_empty());
        let mut full = InputScript {
            steps: MAX_STEPS,
            ..Default::default()
        };
        full.push(&Input::default());
        assert_eq!(full.len() as u64, MAX_STEPS);
    }

    #[test]
    fn a_recording_comes_back_the_same() {
        let key = PhysicalKey::Code;
        let mut input = Input::default();
        let mut recorded = Vec::new();
        let mut step = |input: &mut Input| {
            recorded.push(input.clone());
            input.end_frame();
        };
        input.key_event(key(KeyCode::KeyW), Pressed);
        for _ in 0..90 {
            step(&mut input);
        }
        // E is two actions; Space is tapped between steps.
        input.key_event(key(KeyCode::KeyE), Pressed);
        input.key_event(key(KeyCode::Space), Pressed);
        input.key_event(key(KeyCode::Space), Released);
        step(&mut input);
        step(&mut input);
        input.set_looking(true);
        for _ in 0..3 {
            input.mouse_motion((0.1, -0.0));
            step(&mut input);
        }
        input.set_cursor(Some(Vec2::new(1.0e-7, -3.0e20)));
        step(&mut input);

        let mut script = InputScript::default();
        for input in &recorded {
            script.push(input);
        }
        let text = script.to_ron();
        let again = read(&text).unwrap();
        assert_eq!(again, script, "{text}");
        assert_eq!(again.to_ron(), text);
        let before: Vec<_> = recorded.iter().map(seen).collect();
        let after: Vec<_> = again.inputs().map(|input| seen(&input)).collect();
        assert_eq!(after, before, "{text}");
        // Equal steps are joined into one line.
        let lines: Vec<_> = text.lines().map(str::trim).collect();
        assert_eq!(
            lines[3..lines.len() - 2],
            [
                "(count: 90, hold: [Forward], press: [Forward]),",
                "(count: 2, hold: [Forward, Up, Interact], press: [Up, Jump, Interact]),",
                "(count: 3, hold: [Forward, Up, Interact], look: (0.1, 0.0)),",
                "(hold: [Forward, Up, Interact], cursor: (1e-7, -3e20)),",
            ]
        );
    }

    #[test]
    fn errors_name_the_file_and_the_line() {
        let script = |step: &str| format!("(\n version: 1,\n steps: [\n (),\n {step},\n ],\n)");
        let cases = [
            (script("(hold: [Fly])"), 5, "Fly"),
            (script("(hodl: [Jump])"), 5, "hodl"),
            (script("(look: (inf, 0.0))"), 5, "finite"),
            (script("(cursor: (0.0, NaN))"), 5, "finite"),
            (script("(count: 0)"), 5, "at least 1"),
            (script("(count: 1048576)"), 5, "1048576"),
            (script("(count: )"), 5, "Fix"),
            ("(\n version: 2,\n steps: [],\n)".to_owned(), 2, "version 2"),
        ];
        for (text, line, word) in cases {
            let error = read(&text).unwrap_err().to_string();
            assert!(error.starts_with(&format!("tour.ron:{line}: ")), "{error}");
            assert!(error.contains(word), "{error}");
        }
        assert!(read(&script("(count: 1048575)")).is_ok());
    }
}
