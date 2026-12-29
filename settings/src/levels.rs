use std::error::Error;
use std::path::Path;

use eframe::egui::{self, RichText, Ui};
use ninji_tracker::bests::{self, Bests, GameBests, Records};
use ninji_tracker::config::Config;
use ninji_tracker::overlay::{LEVEL, SESSION, bring_back, put_away};
use ninji_tracker::tally::Tally;
use ninji_tracker::timeline::{SlowSpot, SlowSpots};
use ninji_tracker::timer::clock;

use crate::Window;
use crate::best_times::TYPED;
use crate::compare::KnownLevel;
use crate::import::Import;
use crate::pace::{Ran, Usual};
use crate::runs::Fitting;
use crate::store::{Attempt, LevelName, Store};
use crate::theme::{INK, QUIET, ask, ask_with, row};
use crate::watch::Watch;
use crate::words::{failure, fill, say};

#[derive(Default)]
pub struct LevelData {
    pub level: Option<KnownLevel>,
    pub attempts: Vec<Attempt>,
    pub runs: Vec<(i64, u32)>,
    pub fitting: Fitting,
    pub worst: Option<SlowSpot>,
    pub ran: Option<Ran>,
    pub usual: Usual,
    pub tracked_bests: Bests,
    pub later_bests: Bests,
    pub typed_bests: [String; 4],
}

impl LevelData {
    pub fn read_attempts(&mut self, store: &Store, config: &Config) -> rusqlite::Result<()> {
        self.attempts = store.attempts()?;
        self.tracked_bests = store.bests(config.bests_since)?;
        self.read_later_bests(store, config)
    }

    pub fn read_later_bests(&mut self, store: &Store, config: &Config) -> rusqlite::Result<()> {
        self.later_bests = [None; 4];
        for index in TYPED.into_iter().filter(|&index| config.bests[index].is_some()) {
            self.later_bests[index] = store.bests(config.bests_since.max(config.typed_at[index]))?[index];
        }
        Ok(())
    }

    pub fn show_typed_bests(&mut self, config: &Config) {
        self.typed_bests = config.bests.map(|best| best.map(clock).unwrap_or_default());
    }

    pub fn known_bests(&self, config: &Config) -> Bests {
        let found = config.bests_from.unwrap_or_default().bests(config.game_bests, self.tracked_bests);
        bests::known(found, config.bests, self.later_bests)
    }
}

#[derive(Clone, Copy)]
pub struct LevelForm {
    season: u32,
    number: u32,
    is_new: bool,
}

fn level_text(level: LevelName) -> String {
    let [season, number] = [level.season, level.number].map(|number| format!("{number:02}"));
    fill("Season {}, Level {}", &[&season, &number])
}

fn number_boxes(ui: &mut Ui, season: &mut u32, number: &mut u32) {
    row(ui, |ui| {
        for (name, value) in [(say("Season"), season), (say("Level"), number)] {
            let name = ui.label(RichText::new(name).color(INK));
            let field = egui::DragValue::new(value).range(1..=99).speed(0.1).custom_formatter(|value, _| format!("{value:02}"));
            ui.add(field).labelled_by(name.id);
            ui.add_space(14.0);
        }
    });
}

fn is_next_level(seen: GameBests, before: Option<GameBests>, known: Option<GameBests>) -> bool {
    known == Some(seen) || before.is_some_and(|before| before.iter().zip(seen).any(|(&before, seen)| seen > before))
}

fn move_to(store: &mut Store, folder: &Path, left: i64, next: i64) -> Result<(), Box<dyn Error>> {
    put_away(folder, left)?;
    if !store.use_level(Some(next))? {
        store.start_session()?;
    }
    Ok(())
}

impl Window {
    pub fn current_level(&self) -> Option<LevelName> {
        self.levels.iter().copied().find(|level| Some(level.id) == self.config.level)
    }

    pub fn level_name(&self, ui: &mut Ui) {
        if let Some(level) = self.current_level() {
            ui.label(RichText::new(level_text(level)).color(QUIET));
        }
    }

    pub fn level_picker(&mut self, ui: &mut Ui) {
        let Some(current) = self.current_level() else { return };
        let mut picked = current;
        ui.add_enabled_ui(self.can_save, |ui| {
            let list = egui::ComboBox::from_id_salt("level").width(ui.available_width());
            list.selected_text(level_text(current)).show_ui(ui, |ui| {
                for &level in &self.levels {
                    ui.selectable_value(&mut picked, level, level_text(level));
                }
            });
        });
        if picked != current {
            self.leave_level(picked.season, picked.number, ui.ctx());
        }
        self.ask_to_leave(ui);
    }

    fn leave_level(&mut self, season: u32, number: u32, context: &egui::Context) {
        if self.import.as_mut().is_some_and(Import::has_unadded) {
            self.leaving_for = Some((season, number));
        } else {
            let changed = self.change_level(season, number, context);
            self.show_failed_change(changed);
        }
    }

    fn ask_to_leave(&mut self, ui: &Ui) {
        let Some((season, number)) = self.leaving_for else { return };
        let Some(import) = &self.import else {
            self.leaving_for = None;
            self.leave_level(season, number, ui.ctx());
            return;
        };
        let text = if import.is_done() {
            say(
                "The imported attempts haven't been added yet. To see them again, come back to this level and pick the same recording.",
            )
        } else {
            say("This stops the import. To continue it, come back to this level and pick the same recording.")
        };
        if let Some(confirmed) = ask(ui, say("Switch Level?"), text, say("Switch Level")) {
            self.leaving_for = None;
            if confirmed {
                let changed = self.change_level(season, number, ui.ctx());
                self.show_failed_change(changed);
            }
        }
    }

    fn show_failed_change(&mut self, changed: Result<(), Box<dyn Error>>) {
        if let Err(error) = changed {
            self.problem = Some(failure("The level could not be changed: {}", &error));
        }
    }

    pub fn recover_map(&mut self) {
        let Some(level) = self.config.level.filter(|_| !self.folder.join(LEVEL).is_file()) else { return };
        if let Err(error) = bring_back(&self.folder, level) {
            self.problem = Some(failure("The map of this level could not be opened: {}", &error));
        }
    }

    pub fn settle_levels(&mut self, since: i64, is_sure: bool) {
        let Some(store) = &mut self.store else { return };
        let mut is_moved = false;
        let settled = store.levels().and_then(|levels| {
            let is_known = levels.iter().any(|level| Some(level.id) == self.config.level);
            is_moved = !is_known;
            if levels.is_empty() {
                if !self.can_save {
                    return Ok(levels);
                }
                let (level, was_pressed) = store.sort_into_levels(since, is_sure)?;
                self.config.level = Some(level);
                if was_pressed {
                    self.config.bests_since = 0;
                }
            } else if !is_known && let Some(level) = store.active_level()? {
                let kept = store.kept_level(level)?;
                if kept.is_empty() { self.config.level = Some(level) } else { self.config.take_level(level, &kept) }
            }
            store.use_level(self.config.level)?;
            store.levels()
        });
        match settled {
            Ok(levels) => self.levels = levels,
            Err(error) => self.problem = Some(failure("Your levels could not be read: {}", &error)),
        }
        if is_moved {
            self.load_attempts();
            self.find_runs();
            self.settle_bests();
        }
    }

    fn settle_session(&mut self) -> std::io::Result<bool> {
        let file = self.folder.join(SESSION);
        let mut tally = Tally::load(&file)?;
        if !self.unsent.is_empty() {
            tally.set_shortest(self.config.shortest_attempt);
            tally.resume();
            self.unsent.iter().for_each(|command| command.apply(&mut tally));
            tally.save(&file)?;
            self.unsent.clear();
        }
        Ok(tally.paused())
    }

    fn keep_paused(&self, paused: bool) -> std::io::Result<()> {
        let file = self.folder.join(SESSION);
        let mut tally = Tally::load(&file)?;
        if tally.paused() == paused {
            return Ok(());
        }
        tally.resume();
        tally.set_paused(paused);
        tally.save(&file)
    }

    fn change_level(&mut self, season: u32, number: u32, context: &egui::Context) -> Result<(), Box<dyn Error>> {
        self.restart(context);
        self.clear_run();
        let left = self.config.level;
        let changed = self.swap_level(season, number);
        if self.config.level != left {
            self.begin_level(context);
        } else if self.now.level.is_none() {
            self.start_study();
        }
        changed
    }

    fn swap_level(&mut self, season: u32, number: u32) -> Result<(), Box<dyn Error>> {
        let paused = self.settle_session()?;
        let (Some(store), Some(left)) = (&mut self.store, self.config.level) else { return Ok(()) };
        let earlier = self.levels.iter().find(|level| (level.season, level.number) == (season, number));
        let next = earlier.map_or_else(|| store.add_level(season, number), |level| Ok(level.id))?;
        self.levels = store.levels()?;
        let mut lines = store.kept_level(next)?;
        if lines.is_empty() {
            lines = format!("compare=latest-pb\npb-from={}\n", self.config.bests_from.unwrap_or_default().code());
        }
        let known = Config::read(&lines).game_bests;
        let of_next = self.game_seen.filter(|&seen| is_next_level(seen, self.replaced.flatten(), known));
        let mut kept = self.config.clone();
        if let Some(before) = self.replaced.filter(|_| of_next.is_some() && of_next == self.config.game_bests) {
            kept.game_bests = before;
        }
        store.keep_level(left, &kept.level_lines())?;
        if let Err(error) = move_to(store, &self.folder, left, next) {
            drop(bring_back(&self.folder, left));
            drop(store.use_level(Some(left)));
            return Err(error);
        }
        let on_screen = self.game_seen.take().or(self.config.game_bests);
        self.replaced = None;
        self.config.take_level(next, &lines);
        if of_next.is_some() {
            self.config.game_bests = of_next;
            self.config.old_game_bests = None;
        } else {
            self.config.old_game_bests = on_screen.or(self.config.old_game_bests);
        }
        self.save();
        bring_back(&self.folder, next)?;
        Ok(self.keep_paused(paused)?)
    }

    pub fn clear_run(&mut self) {
        self.study = None;
        self.review = None;
        self.spot = None;
        self.line.clear();
        self.slow = SlowSpots::default();
    }

    fn begin_level(&mut self, context: &egui::Context) {
        self.removed.clear();
        self.removing.clear();
        self.confirming = false;
        self.watch = Watch::default();
        self.import = None;
        self.now = LevelData { level: KnownLevel::load(&self.folder, context), ..LevelData::default() };
        self.kept = None;
        self.compared = None;
        self.records = Records::default();
        self.counts = Tally::load(&self.folder.join(SESSION)).unwrap_or_default().counts();
        self.load_attempts();
        self.find_runs();
        self.settle_bests();
        if self.now.level.is_none() {
            self.start_study();
        }
    }

    pub fn choose_first_level(&mut self, ui: &mut Ui) {
        let Some(current) = self.current_level() else { return };
        let mut typed = current;
        ui.add_space(4.0);
        number_boxes(ui, &mut typed.season, &mut typed.number);
        if typed != current {
            let changed = self.number_level(current.id, typed.season, typed.number);
            self.show_failed_change(changed);
        }
    }

    pub fn level_button(&mut self, ui: &mut Ui, name: &str, is_new: bool) {
        let Some(level) = self.current_level() else { return };
        if ui.add_enabled(self.can_save, egui::Button::new(name)).clicked() {
            let number = level.number + u32::from(is_new);
            self.level_form = Some(LevelForm { season: level.season, number, is_new });
        }
    }

    pub fn show_level_form(&mut self, ui: &mut Ui) {
        let (Some(mut form), Some(current)) = (self.level_form, self.current_level()) else { return };
        let earlier = self.levels.iter().find(|level| (level.season, level.number) == (form.season, form.number));
        let is_current = earlier.is_some_and(|level| level.id == current.id);
        let (title, action) = match (form.is_new, earlier.is_some() && !is_current) {
            (true, true) => (say("Start New Level"), say("Go Back to This Level")),
            (true, false) => (say("Start New Level"), say("Start New Level")),
            (false, _) => (say("Change Number"), say("Save")),
        };
        let is_ready = if form.is_new { !is_current } else { earlier.is_none() };
        let answer = ask_with(ui, title, action, is_ready, |ui| {
            number_boxes(ui, &mut form.season, &mut form.number);
        });
        self.level_form = Some(form).filter(|_| answer.is_none());
        if answer != Some(true) {
            return;
        }
        if form.is_new {
            self.leave_level(form.season, form.number, ui.ctx());
        } else {
            let changed = self.number_level(current.id, form.season, form.number);
            self.show_failed_change(changed);
        }
    }

    fn number_level(&mut self, level: i64, season: u32, number: u32) -> Result<(), Box<dyn Error>> {
        let Some(store) = &self.store else { return Ok(()) };
        store.number_level(level, season, number)?;
        self.levels = store.levels()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::SystemTime;

    use ninji_tracker::attempts::Outcome;
    use ninji_tracker::control::{Command, Ended};
    use ninji_tracker::level::{Level, Section};
    use ninji_tracker::overlay::write_level;

    use super::*;
    use crate::setup::Step;
    use crate::theme::dress;

    fn finish(window: &mut Window, time: u32, part_one: u32) {
        let ended = Ended { outcome: Outcome::Finished, time: Some(time), part_one: Some(part_one), reached: None };
        window.record(ended, SystemTime::now());
    }

    #[test]
    fn times_of_the_next_level_are_recognized() {
        let (here, faster, slower) = ([1352, 1590, 2942, 2972], [1352, 1590, 2942, 2960], [1400, 1500, 2900, 2950]);
        assert!(!is_next_level(faster, Some(here), None) && !is_next_level(faster, None, Some(here)));
        assert!(is_next_level(slower, Some(here), None) && is_next_level(faster, None, Some(faster)));
    }

    fn empty_home(name: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        drop(fs::remove_dir_all(&home));
        fs::create_dir_all(home.join("overlay")).unwrap();
        home
    }

    #[test]
    fn setup_gives_the_first_level_its_number() {
        let home = empty_home("setup-test");
        let context = egui::Context::default();
        let open = || Window::new(&home.join("none.exe"), &home, &context);
        let shown = |window: &Window| window.current_level().map(|level| (level.season, level.number, window.levels.len()));
        let mut window = open();
        assert_eq!(window.steps[0], Step::Language { with_level: true });
        assert_eq!(shown(&window), Some((8, 2, 1)));
        let tab = || egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let typed = |text: &str| Some(egui::Event::Text(text.to_owned()));
        for event in [None, Some(tab()), None, typed("9"), Some(tab()), None, typed("05"), Some(tab()), None] {
            let input = egui::RawInput { events: event.into_iter().collect(), ..Default::default() };
            context.run_ui(input, |ui| window.choose_first_level(ui)).textures_delta.clear();
        }
        assert_eq!(shown(&window), Some((9, 5, 1)));
        drop(window);
        let mut window = open();
        assert_eq!(shown(&window), Some((9, 5, 1)));
        finish(&mut window, 2966, 1370);
        drop(window);
        assert_eq!(open().steps[0], Step::Language { with_level: false });
        fs::remove_dir_all(home).unwrap();
    }

    fn click(window: &mut Window, context: &egui::Context, x: f32, y: f32) {
        let pos = egui::pos2(x, y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for event in [egui::Event::PointerMoved(pos), button(true), button(false), egui::Event::PointerGone] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1220.0, 860.0));
            let input = egui::RawInput { events: vec![event], screen_rect: Some(screen), ..Default::default() };
            context.run_ui(input, |ui| window.pages(ui)).textures_delta.clear();
        }
    }

    #[test]
    fn switching_levels_during_an_import_asks_first() {
        let home = empty_home("leave-test");
        let context = egui::Context::default();
        dress(&context);
        let mut window = Window::new(&home.join("none.exe"), &home, &context);
        window.leave_level(8, 3, &context);
        assert_eq!(window.current_level().map(|level| level.number), Some(3));
        let (folder, video) = (window.import_folder(), home.join("run.mkv"));
        let import = Import::start(Path::new("cmd.exe"), Path::new("none.exe"), video, &folder, &window.folder, context.clone());
        window.import = Some(import.unwrap());
        window.leave_level(8, 2, &context);
        assert_eq!(window.current_level().map(|level| level.number), Some(3));
        assert!(window.import.is_some() && window.leaving_for == Some((8, 2)));
        for event in [egui::Event::PointerGone, egui::Event::PointerGone] {
            let input = egui::RawInput { events: vec![event], ..Default::default() };
            context.run_ui(input, |ui| window.ask_to_leave(ui)).textures_delta.clear();
        }
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput { events: vec![escape], ..Default::default() };
        context.run_ui(input, |ui| window.ask_to_leave(ui)).textures_delta.clear();
        assert!(window.import.is_some() && window.leaving_for.is_none());
        assert_eq!(window.current_level().map(|level| level.number), Some(3));
        window.change_level(8, 2, &context).unwrap();
        assert!(window.import.is_none() && window.import_folder() != folder);
        window.leaving_for = Some((8, 3));
        context.run_ui(egui::RawInput::default(), |ui| window.ask_to_leave(ui)).textures_delta.clear();
        assert_eq!((window.leaving_for, window.current_level().map(|level| level.number)), (None, Some(3)));
        drop(window);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_top_trash_can_removes_what_the_filters_show() {
        let home = empty_home("click-test");
        let context = egui::Context::default();
        dress(&context);
        let mut window = Window::new(&home.join("none.exe"), &home, &context);
        for time in [3000, 2966, 2980] {
            finish(&mut window, time, 1370);
        }
        click(&mut window, &context, 69.0, 202.0);
        click(&mut window, &context, 1165.0, 152.0);
        assert_eq!((window.removing.len(), window.now.attempts.len()), (3, 3));
        click(&mut window, &context, 570.0, 472.0);
        assert_eq!((window.removing.len(), window.now.attempts.len()), (0, 3));
        click(&mut window, &context, 1165.0, 152.0);
        click(&mut window, &context, 481.0, 472.0);
        assert_eq!((window.removed.len(), window.now.attempts.len()), (1, 0));
        click(&mut window, &context, 480.0, 146.0);
        assert_eq!((window.removed.len(), window.now.attempts.len()), (0, 3));
        drop(window);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn many_attempts_can_be_removed_and_brought_back() {
        let home = empty_home("remove-test");
        let context = egui::Context::default();
        let mut window = Window::new(&home.join("none.exe"), &home, &context);
        finish(&mut window, 3000, 1400);
        window.start_session(&context);
        window.unsent.clear();
        finish(&mut window, 2966, 1370);
        finish(&mut window, 2980, 1380);
        window.remove(window.now.attempts.clone());
        assert_eq!((window.now.attempts.len(), window.bests()[3], window.removed.len()), (0, None, 1));
        assert_eq!(window.unsent, [2966, 2980].map(|time| Command::Remove(Outcome::Finished, Some(time))));
        window.unsent.clear();
        window.undo_removal();
        assert_eq!((window.now.attempts.len(), window.bests()[3], window.removed.len()), (3, Some(2966), 0));
        assert_eq!(window.unsent, [2966, 2980].map(|time| Command::Add(Outcome::Finished, Some(time))));

        window.remove(window.now.attempts.clone());
        finish(&mut window, 3100, 1500);
        window.remove(window.now.attempts.clone());
        window.start_session(&context);
        window.unsent.clear();
        window.undo_removal();
        assert_eq!((window.now.attempts.len(), window.bests()[3]), (1, Some(3100)));
        window.undo_removal();
        assert_eq!((window.now.attempts.len(), window.bests()[3], window.removed.len()), (4, Some(2966), 0));
        assert!(window.unsent.is_empty());

        let level = window.current_level().unwrap();
        window.change_level(level.season, level.number + 1, &context).unwrap();
        drop(window);
        let window = Window::new(&home.join("none.exe"), &home, &context);
        assert!(window.now.attempts.is_empty());
        assert_eq!(window.steps[0], Step::Language { with_level: false });
        drop(window);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_whole_app_moves_to_the_picked_level() {
        let home = empty_home("window-test");
        let picture =
            Section { width: 4, height: 2, colors: vec![[9; 3]; 8], ground: vec![0; 8], flags: vec![1; 8], path: Vec::new() };
        write_level(&home.join("overlay"), &Level { total: 2966, sections: vec![picture] }).unwrap();
        let context = egui::Context::default();
        let open = || Window::new(&home.join("none.exe"), &home, &context);

        let mut window = open();
        window.config.game_bests = Some([1352, 1590, 2942, 2972]);
        finish(&mut window, 2966, 1370);
        let first = window.current_level().unwrap();
        let bests = [Some(1352), Some(1590), Some(2942), Some(2966)];
        assert_eq!(window.bests(), bests);
        let session = window.session();
        fs::write(window.folder.join(SESSION), "from=0\nfailed=5\nfinished=2\n").unwrap();
        let counts = Tally::load(&window.folder.join(SESSION)).unwrap().counts();

        window.unsent.push(Command::Remove(Outcome::Failed, None));
        window.change_level(8, 7, &context).unwrap();
        assert_eq!((window.levels.len(), window.now.attempts.len(), window.bests()), (2, 0, [None; 4]));
        assert!(window.now.level.is_none() && !window.folder.join(LEVEL).exists());
        assert!(window.session() != session && window.counts == Tally::default().counts());
        finish(&mut window, 4000, 2000);
        assert_eq!(window.bests()[3], Some(4000));
        drop(window);

        let mut window = open();
        assert_eq!((window.bests()[3], window.current_level().unwrap().number), (Some(4000), 7));
        window.unsent.push(Command::Pause);
        window.game_seen = Some([1352, 1590, 2942, 2972]);
        window.change_level(first.season, first.number, &context).unwrap();
        assert_eq!((window.bests(), window.now.attempts.len(), window.levels.len()), (bests, 1, 2));
        assert!(window.now.level.is_some() && window.folder.join(LEVEL).exists());
        assert!(Tally::load(&window.folder.join(SESSION)).unwrap().paused());
        assert_eq!((window.config.game_bests, window.config.old_game_bests), (Some([1352, 1590, 2942, 2972]), None));
        assert_eq!((window.session(), window.counts.failed + 1), (session, counts.failed));
        drop(window);
        assert_eq!(open().session(), session);
        fs::remove_file(home.join("data/settings.txt")).unwrap();
        assert_eq!(open().current_level(), Some(first));
        fs::remove_dir_all(home).unwrap();
    }
}
