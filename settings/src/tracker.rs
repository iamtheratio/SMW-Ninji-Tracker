use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use ninji_tracker::config::Config;
use ninji_tracker::control::{Command, Message};
use ninji_tracker::recording::background;

const CLOSING_TIME: Duration = Duration::from_secs(1);

pub struct Tracker {
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<(Message, SystemTime)>,
}

impl Tracker {
    pub fn start(
        program: &Path,
        ffmpeg: &Path,
        config: &Config,
        folder: &Path,
        window: egui::Context,
        spot_is_shown: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        let mut child = background(program)
            .arg("live")
            .arg(ffmpeg)
            .arg(&config.camera)
            .arg(folder)
            .args(config.area.map(|area| area.write()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take();
        let (sender, messages) = mpsc::channel();
        if let Some(output) = child.stdout.take() {
            thread::spawn(move || {
                let lines = BufReader::new(output).lines().map_while(Result::ok);
                for message in lines.filter_map(|line| Message::read(&line)) {
                    let shown = !matches!(message, Message::Spot(_)) || spot_is_shown.load(Ordering::Relaxed);
                    if sender.send((message, SystemTime::now())).is_err() {
                        break;
                    }
                    if shown {
                        window.request_repaint();
                    }
                }
            });
        }
        Ok(Self { child, input, messages })
    }

    pub fn messages(&self) -> Vec<(Message, SystemTime)> {
        self.messages.try_iter().collect()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn send(&mut self, command: Command) -> bool {
        let line = command.line();
        self.input.as_mut().is_some_and(|input| writeln!(input, "{line}").and_then(|()| input.flush()).is_ok())
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.input = None;
        let started = Instant::now();
        while self.is_running() && started.elapsed() < CLOSING_TIME {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
