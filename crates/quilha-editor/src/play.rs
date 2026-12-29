//! Plays the scene in a process of its own, so that nothing of it can touch what
//! is being edited.
//!
//! The scene goes to the standard input of the child, after a line with its size
//! in bytes. The input stays open while the editor lives: its end tells the
//! child to stop, even if the editor was killed.

use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};

use quilha_engine::render::{Lighting, Resolution};
use quilha_engine::scene::{Document, SceneApp};
use quilha_engine::{App, Input, RunOptions};

use crate::paint::EditorError;
use crate::state::has_walker;
use crate::texts::{self, ERROR_MARK, Language, Message, NEW_FILE, note};

/// How much of what the child tells is kept.
const TAIL: usize = 64 << 10;

/// A game in its own process. Dropping it ends the process.
pub struct Playing {
    child: Child,
    /// The last that the child told, once it has ended.
    told: Receiver<Vec<u8>>,
    /// Holds the input of the child, which must not end before this.
    _input: JoinHandle<io::Result<ChildStdin>>,
    stopped: bool,
}

impl Playing {
    /// Plays `document` as it is, saved or not. `editor` runs this program.
    /// `language` is the one of the title of the window.
    /// `wake` is called, from another thread, when the game ends.
    pub fn start(
        mut editor: Command,
        document: &Document,
        language: Language,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, Message> {
        let text = document
            .to_ron()
            .map_err(|errors| Message::of(|language| texts::errors(language, &errors)))?;
        editor.args(["--play", "--language", language.code()]);
        if let Some(path) = document.path() {
            // A name may start with a dash.
            editor.arg("--").arg(path);
        }
        let mut child = editor
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| cannot_play(&error))?;
        let (Some(mut stdin), Some(stderr)) = (child.stdin.take(), child.stderr.take()) else {
            unreachable!("both were asked for");
        };
        // In threads: a pipe that is full stops who writes to it.
        let input = thread::spawn(move || {
            writeln!(stdin, "{}", text.len())?;
            stdin.write_all(text.as_bytes())?;
            stdin.flush()?;
            Ok(stdin)
        });
        let (sender, told) = channel();
        thread::spawn(move || {
            let _ = sender.send(listen(stderr));
            wake();
        });
        Ok(Self {
            child,
            told,
            _input: input,
            stopped: false,
        })
    }

    /// Ends the game. It is over once [`Self::ended`] tells so.
    pub fn stop(&mut self) {
        self.stopped = true;
        // It fails if the game has just ended by itself.
        let _ = self.child.kill();
    }

    /// `None` while it is played, and then once how it went.
    pub fn ended(&mut self) -> Option<Result<(), Message>> {
        let told = self.told.try_recv().ok()?;
        // It has closed its output, so this is short.
        let status = self.child.wait();
        if self.stopped {
            return Some(Ok(()));
        }
        Some(match status {
            Ok(status) => verdict(status, &String::from_utf8_lossy(&told)),
            Err(error) => Err(cannot_play(&error)),
        })
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Passes on what the child tells, until it ends, and returns the last of it.
fn listen(mut from: ChildStderr) -> Vec<u8> {
    let mut last = Vec::new();
    let mut part = [0; 4096];
    loop {
        match from.read(&mut part) {
            Ok(0) => return last,
            Ok(count) => {
                let _ = io::stderr().write_all(&part[..count]);
                last.extend_from_slice(&part[..count]);
                last.drain(..last.len().saturating_sub(TAIL));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return last,
        }
    }
}

pub(crate) fn cannot_play(error: &io::Error) -> Message {
    Message::of(|language| texts::cannot_play(language, error))
}

/// What the child tells last if it fails: in every language, since the one of
/// the editor may change after it.
pub fn last_words(text: impl Fn(Language) -> String) -> String {
    let words = Language::ALL.map(|language| {
        let mark = ERROR_MARK.get(language);
        format!("{mark}{}", text(language))
    });
    words.join("\n")
}

/// The other end of [`last_words`].
fn read_words(told: &str) -> Option<Message> {
    let from = |told: &str, language| {
        let mark = ERROR_MARK.get(language);
        let at = last_line(told, mark)?;
        Some((at, told[at + mark.len()..].trim().to_owned()))
    };
    let (at, portuguese) = from(told, Language::Portuguese)?;
    let (_, english) = from(&told[..at], Language::English)?;
    Some(Message::of(|language| {
        let detail = match language {
            Language::English => &english,
            Language::Portuguese => &portuguese,
        };
        texts::play_failed(language, detail)
    }))
}

/// Where the last line that starts with `mark` is.
fn last_line(told: &str, mark: &str) -> Option<usize> {
    let mut starts = told.rmatch_indices(mark).map(|(at, _)| at);
    starts.find(|&at| at == 0 || told.as_bytes()[at - 1] == b'\n')
}

fn verdict(status: ExitStatus, told: &str) -> Result<(), Message> {
    if status.success() {
        return Ok(());
    }
    Err(read_words(told).unwrap_or_else(|| {
        // A panic, or a fault that says nothing.
        let detail = last_line(told, "thread '").map_or("", |at| told[at..].trim());
        Message::of(|language| texts::play_crashed(language, status.code(), detail))
    }))
}

/// The child: plays the scene of the standard input as if it came from `path`,
/// until its window is closed or the input ends. With `steps`, it takes as many
/// without a window, for tests.
pub fn play(
    path: Option<&Path>,
    steps: Option<u64>,
    language: Language,
    lighting: Lighting,
    resolution: Resolution,
) -> Result<(), EditorError> {
    let document = receive(&mut io::stdin().lock(), path)?;
    thread::spawn(|| {
        // The editor writes nothing else, so this waits for its end.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(0);
    });
    let mut app = open(&document, language)?;
    match steps {
        Some(steps) => {
            let inputs = (0..steps).map(|_| Input::default());
            quilha_engine::simulate(app.as_mut(), inputs);
        }
        None => {
            let options = RunOptions {
                lighting,
                resolution,
                ..RunOptions::default()
            };
            quilha_engine::run(app.as_mut(), options)?;
        }
    }
    Ok(())
}

fn receive(from: &mut impl BufRead, path: Option<&Path>) -> Result<Document, EditorError> {
    let failed = |error: io::Error| EditorError::NoScene(Message::of(|_| error.to_string()));
    let mut size = String::new();
    // Enough for any number, whatever comes.
    from.by_ref()
        .take(32)
        .read_line(&mut size)
        .map_err(failed)?;
    let size: u64 = size
        .trim()
        .parse()
        .map_err(|_| EditorError::NoScene(note::NO_SIZE.into()))?;
    let mut text = String::new();
    from.by_ref()
        .take(size)
        .read_to_string(&mut text)
        .map_err(failed)?;
    if text.len() as u64 != size {
        return Err(EditorError::NoScene(note::HALF_SCENE.into()));
    }
    let document = match path {
        Some(path) => Document::from_text(&text, path),
        None => Document::from_ron(&text, Path::new(NEW_FILE.get(Language::English))),
    };
    document.map_err(|errors| {
        EditorError::Scene(Message::of(|language| texts::errors(language, &errors)))
    })
}

/// With its rules or, without a `Walker`, with a free camera: rules would hold
/// the mouse, and there would be nobody to move with it.
fn open(document: &Document, language: Language) -> Result<Box<dyn App>, EditorError> {
    if has_walker(document) {
        return Ok(Box::new(demo_catalog::open_game(document)?));
    }
    let file = document.path().and_then(Path::file_name);
    let file = file.map(|file| file.to_string_lossy());
    let title = texts::free_camera_title(language, file.as_deref());
    Ok(Box::new(SceneApp::from_document(title, document)))
}

#[cfg(test)]
mod tests {
    use quilha_engine::CursorMode;

    use super::*;

    const PT: Language = Language::Portuguese;

    const BOX: &str = r#"(version: 1, entities: [(id: "box", components: [Shape(Cube)])])"#;

    fn sent(size: usize, text: &str) -> Result<Document, EditorError> {
        let sent = format!("{size}\n{text}");
        receive(&mut sent.as_bytes(), Some(Path::new("a/room.ron")))
    }

    #[test]
    fn the_scene_comes_with_its_size_and_its_path() {
        let document = sent(BOX.len(), &format!("{BOX}more")).unwrap();
        assert_eq!(document.path(), Some(Path::new("a/room.ron")));
        assert!(document.entity("box").is_some());

        let error = sent(BOX.len() + 1, BOX).err().unwrap().text(PT);
        assert!(error.contains("parou no meio"), "{error}");
        let error = receive(&mut "".as_bytes(), None).err().unwrap();
        assert!(error.text(PT).contains("primeira linha"), "{error}");
        assert!(error.to_string().contains("first line"), "{error}");
        let bad = BOX.replace("Cube", "Cub");
        let error = sent(bad.len(), &bad).err().unwrap().text(PT);
        assert!(error.contains("room.ron, linha 1"), "{error}");
    }

    #[test]
    fn the_editor_reads_the_last_words_in_every_language() {
        let bad = sent(3, "(").err().unwrap();
        let told = format!(
            "a log\nerror: of a log\n{}\n",
            last_words(|language| bad.text(language))
        );
        let read = read_words(&told).unwrap();
        for language in Language::ALL {
            let expected = texts::play_failed(language, &bad.text(language));
            assert_eq!(read.get(language), expected);
        }
        // Of the options, which come from another place.
        assert_eq!(read_words("error: unexpected argument\n"), None);
    }

    #[test]
    fn without_a_walker_the_mouse_is_free_and_the_title_tells_how_to_leave() {
        let app = open(&sent(BOX.len(), BOX).unwrap(), PT).unwrap();
        let mode = app.window_mode();
        assert_eq!(mode.cursor, CursorMode::LookWithRightButton);
        assert!(mode.escape_closes);
        assert!(app.title().contains("Esc fecha"), "{}", app.title());

        let walker = BOX.replace("Shape(Cube)", "Transform(), Walker()");
        let app = open(&sent(walker.len(), &walker).unwrap(), PT).unwrap();
        assert_eq!(app.window_mode().cursor, CursorMode::Captured);
    }
}
