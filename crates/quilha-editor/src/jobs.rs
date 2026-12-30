//! What goes on outside of the interface: the game and the bake.

use std::any::Any;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use quilha_engine::scene::Document;

use crate::play::{Playing, cannot_play};
use crate::state::{Editor, Options, Request};
use crate::texts::{self, Language, Message};

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Does what an [`Editor`] requests, and tells it the end.
///
/// A bake cannot be stopped. If the program ends before it, the light file stays
/// as it was, for it is only replaced when the new one is whole.
pub struct Jobs {
    /// Called, from another thread, when [`Self::collect`] has something to do.
    wake: Wake,
    /// The program that plays, given another one by tests.
    program: fn() -> io::Result<Command>,
    baking: Option<Receiver<Result<(), Message>>>,
    playing: Option<Playing>,
}

impl Jobs {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            wake: Arc::new(wake),
            program: || std::env::current_exe().map(Command::new),
            baking: None,
            playing: None,
        }
    }

    /// Plays with another program, which has to take the arguments of
    /// `quilha-editor`.
    pub fn with_program(self, program: fn() -> io::Result<Command>) -> Self {
        Self { program, ..self }
    }

    /// Starts what was requested. Returns whether the editor has to close.
    pub fn serve(&mut self, editor: &mut Editor) -> bool {
        let mut close = false;
        for request in editor.take_requests() {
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

/// Runs `work` in a thread. Whatever happens, there is a result, and then `wake`.
fn run(
    wake: Wake,
    work: impl FnOnce() -> Result<(), Message> + Send + 'static,
) -> Receiver<Result<(), Message>> {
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
        let end = run(Arc::new(move || sender.send(()).unwrap()), || {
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
