use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;

use crate::level::Level;
use crate::recording::Frame;
use crate::study::Study;
use crate::timer::Place;

const WAITING_FRAMES: usize = 32;

pub struct Mapper {
    frames: SyncSender<(Vec<u8>, Vec<u8>)>,
    level: Receiver<Level>,
}

impl Mapper {
    pub fn start(place: Option<Place>) -> Self {
        let (frames, arriving) = mpsc::sync_channel::<(Vec<u8>, Vec<u8>)>(WAITING_FRAMES);
        let (done, level) = mpsc::channel();
        thread::spawn(move || {
            let mut study = Study::live(place);
            for (gray, color) in arriving {
                study.feed(&gray, &color);
                if let Some(level) = study.take_best() {
                    let _ = done.send(level);
                    return;
                }
            }
        });
        Self { frames, level }
    }

    pub fn feed(&self, frame: &Frame) -> Option<Level> {
        let _ = self.frames.try_send((frame.gray.clone(), frame.color.clone()));
        self.level.try_recv().ok()
    }
}
