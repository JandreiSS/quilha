//! What goes on outside of the interface: the game and the bake.

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use quilha_engine::scene::Document;

use crate::play::{Playing, cannot_play};
use crate::state::{Editor, Options, Request};
use crate::texts::{self, Language, Message, note};
use crate::update::{Fetched, Installed, Number, Release, Source, without_console};

type Wake = Arc<dyn Fn() + Send + Sync>;
/// Of what a thread does.
type End<T> = Receiver<Result<T, Message>>;

/// Does what an [`Editor`] requests, and tells it the end.
///
/// A bake cannot be stopped. If the program ends before it, the light file stays
/// as it was, for it is only replaced when the new one is whole.
pub struct Jobs {
    /// Called, from another thread, when [`Self::collect`] has something to do.
    wake: Wake,
    /// The program that plays, given another one by tests.
    program: fn() -> io::Result<Command>,
    /// The one that imports, which is the only one that reads FBX.
    importer: fn() -> io::Result<Command>,
    importing: Option<End<()>>,
    packing: Option<End<()>>,
    baking: Option<End<()>>,
    playing: Option<Playing>,
    source: Source,
    installed: Option<Installed>,
    looking: Option<End<Option<Release>>>,
    fetching: Option<End<Fetched>>,
    fetched: Option<Fetched>,
}

impl Jobs {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            wake: Arc::new(wake),
            program: || std::env::current_exe().map(Command::new),
            importer: quilha,
            importing: None,
            packing: None,
            baking: None,
            playing: None,
            source: Source::chosen(),
            installed: Installed::here(),
            looking: None,
            fetching: None,
            fetched: None,
        }
    }

    /// Plays with another program, which has to take the arguments of
    /// `quilha-editor`.
    pub fn with_program(self, program: fn() -> io::Result<Command>) -> Self {
        Self { program, ..self }
    }

    /// Imports with another program, which has to take the arguments of `quilha`.
    pub fn with_importer(self, importer: fn() -> io::Result<Command>) -> Self {
        Self { importer, ..self }
    }

    /// Looks for new versions and for packs elsewhere, as if the editor was `installed` so.
    pub fn with_updates(self, source: Source, installed: Option<Installed>) -> Self {
        Self {
            source,
            installed,
            ..self
        }
    }

    /// Whether this editor can put a new version in its place.
    pub fn can_update(&self) -> bool {
        self.installed.is_some()
    }

    /// Starts what was requested. Returns whether the editor has to close.
    pub fn serve(&mut self, editor: &mut Editor) -> bool {
        let mut close = false;
        let mut requests = VecDeque::from(editor.take_requests());
        while let Some(request) = requests.pop_front() {
            match request {
                Request::Bake(document) => self.bake(document),
                Request::Play(document) => {
                    let options = editor.options;
                    if let Err(error) = self.play(&document, editor.language, options) {
                        editor.play_ended(Err(error));
                    }
                }
                Request::StopPlay => {
                    if let Some(playing) = &mut self.playing {
                        playing.stop();
                    }
                }
                Request::Close => close = true,
                Request::Import { file, to } => match (self.importer)() {
                    Ok(program) => {
                        self.importing = Some(run(Arc::clone(&self.wake), move || {
                            import(program, &file, &to)
                        }));
                    }
                    Err(error) => {
                        editor.import_ended(Err(no_importer(&error)));
                        // The next one in the line, which no other frame would ask for.
                        requests.extend(editor.take_requests());
                        // For what was told to be seen.
                        (self.wake)();
                    }
                },
                Request::FetchPack { pack, to } => {
                    let source = self.source.clone();
                    self.packing = Some(run(Arc::clone(&self.wake), move || {
                        source.fetch_pack(pack, &to)
                    }));
                }
                Request::LookForUpdate => {
                    let source = self.source.clone();
                    self.looking = Some(run(Arc::clone(&self.wake), move || {
                        source.look(Number::of_this())
                    }));
                }
                Request::FetchUpdate(number) => {
                    if let Err(error) = self.fetch(number) {
                        editor.update_fetched(Err(error));
                    }
                }
                Request::InstallUpdate => match self.install() {
                    Ok(()) => close = true,
                    Err(error) => editor.update_fetched(Err(error)),
                },
            }
        }
        close
    }

    /// Tells the editor what has ended.
    pub fn collect(&mut self, editor: &mut Editor) {
        if let Some(result) = self.baking.as_ref().and_then(|end| end.try_recv().ok()) {
            self.baking = None;
            editor.bake_ended(result);
        }
        if let Some(result) = self.importing.as_ref().and_then(|end| end.try_recv().ok()) {
            self.importing = None;
            editor.import_ended(result);
        }
        if let Some(result) = self.packing.as_ref().and_then(|end| end.try_recv().ok()) {
            self.packing = None;
            editor.pack_fetched(result);
        }
        if let Some(result) = self.looking.as_ref().and_then(|end| end.try_recv().ok()) {
            self.looking = None;
            editor.looked_for_update(result);
        }
        if let Some(result) = self.fetching.as_ref().and_then(|end| end.try_recv().ok()) {
            self.fetching = None;
            editor.update_fetched(result.map(|fetched| self.fetched = Some(fetched)));
        }
        if let Some(result) = self.playing.as_mut().and_then(Playing::ended) {
            self.playing = None;
            editor.play_ended(result);
        }
    }

    fn play(
        &mut self,
        document: &Document,
        language: Language,
        options: Options,
    ) -> Result<(), Message> {
        let mut program = (self.program)().map_err(|error| cannot_play(&error))?;
        program.args(["--lighting", options.lighting.name()]);
        program.args(["--resolution", options.resolution.name()]);
        program.args(["--upscaler", options.upscaler.name()]);
        let wake = Arc::clone(&self.wake);
        self.playing = Some(Playing::start(program, document, language, move || {
            wake();
        })?);
        Ok(())
    }

    fn fetch(&mut self, number: Number) -> Result<(), Message> {
        let installed = self.installed.clone().ok_or(note::UPDATE_COMPILED)?;
        let source = self.source.clone();
        self.fetching = Some(run(Arc::clone(&self.wake), move || {
            source.fetch(number, &installed)
        }));
        Ok(())
    }

    fn install(&mut self) -> Result<(), Message> {
        let installed = self.installed.as_ref().ok_or(note::UPDATE_COMPILED)?;
        let fetched = self.fetched.take().ok_or(note::UPDATE_NO_NETWORK)?;
        fetched
            .install(installed)
            .map_err(|error| Message::of(|language| texts::update_not_installed(language, &error)))
    }

    fn bake(&mut self, document: Document) {
        self.baking = Some(run(Arc::clone(&self.wake), move || {
            // It opens the GPU by itself, apart from the one of the interface.
            let baked = quilha_engine::bake(&document);
            baked
                .map(drop)
                .map_err(|error| Message::of(|language| texts::bake_failed(language, &error)))
        }));
    }
}

/// The program `quilha`, which the installers put beside this one.
fn quilha() -> io::Result<Command> {
    let name = format!("quilha{}", std::env::consts::EXE_SUFFIX);
    let program = std::env::current_exe()?.with_file_name(name);
    if program.is_file() {
        Ok(Command::new(program))
    } else {
        Err(io::ErrorKind::NotFound.into())
    }
}

fn no_importer(error: &io::Error) -> Message {
    tracing::warn!("could not run quilha: {error}");
    note::NO_IMPORTER.into()
}

/// Makes the files of a character and its clips in the folder `to`.
fn import(mut program: Command, file: &Path, to: &Path) -> Result<(), Message> {
    // In one word each: a name may start with a dash.
    let mut out = OsString::from("--out=");
    out.push(to);
    let mut together = OsString::from("--together=");
    together.push(file.file_stem().unwrap_or_default());
    program
        .arg("import")
        .args([out, together])
        .arg("--")
        .arg(file);
    program.stdin(Stdio::null());
    without_console(&mut program);
    let output = program.output().map_err(|error| no_importer(&error))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    // After what it logs.
    let error = said
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("error: "));
    let error = error.unwrap_or(said.trim()).to_owned();
    if error.contains("already exists") {
        return Err(note::IMPORT_EXISTS.into());
    }
    Err(Message::of(|language| {
        texts::import_failed(language, &error)
    }))
}

/// Runs `work` in a thread. Whatever happens, there is a result, and then `wake`.
fn run<T: Send + 'static>(
    wake: Wake,
    work: impl FnOnce() -> Result<T, Message> + Send + 'static,
) -> End<T> {
    let (sender, end) = channel();
    thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(work));
        let result = result.unwrap_or_else(|panic| Err(broken(&*panic)));
        // Nobody waits for it if the editor was closed.
        let _ = sender.send(result);
        wake();
    });
    end
}

/// What a panic is told as.
pub fn broken(panic: &(dyn Any + Send)) -> Message {
    let detail = panic.downcast_ref::<String>().map(String::as_str);
    let detail = detail.or_else(|| panic.downcast_ref::<&str>().copied());
    Message::of(|language| texts::broken(language, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_of_the_thread_is_an_error() {
        let (sender, woken) = channel();
        let end = run::<()>(Arc::new(move || sender.send(()).unwrap()), || {
            panic!("the light broke")
        });
        woken.recv().unwrap();
        let error = end.try_recv().unwrap().unwrap_err();
        for language in Language::ALL {
            let error = error.get(language);
            assert!(error.contains("the light broke"), "{error}");
        }
    }
}
