use std::fs;

use ninji_tracker::control::Message;
use ninji_tracker::level::{Level, SEEN, Section, Step};
use ninji_tracker::overlay::{
    LEVEL, bring_back, keep_ended, level_file, put_away, run_file, save_ended, saved_runs, write_level,
};

fn section() -> Section {
    let step = |time, x| Step { time, camera: (0, 0), mario: Some((x, 50)) };
    let path = vec![step(0, 100), step(10, 120), step(20, 110), step(30, 140), Step { time: 32, camera: (4, 0), mario: None }];
    Section { width: 3, height: 2, colors: vec![[1, 2, 3]; 6], ground: vec![7; 6], flags: vec![SEEN; 6], path }
}

#[test]
fn a_level_survives_saving_and_refuses_damage() {
    let folder = std::env::temp_dir().join(format!("ninji-level-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("level.bin");
    let level = Level { total: 2972, sections: vec![section(), section()] };
    level.save(&file).unwrap();
    assert_eq!(Level::load(&file), Some(level));
    let bytes = fs::read(&file).unwrap();
    let mut huge = bytes.clone();
    huge[16..20].copy_from_slice(&i32::MAX.to_le_bytes());
    for damaged in [&bytes[..bytes.len() - 1], &bytes[..10], &[], &huge] {
        fs::write(&file, damaged).unwrap();
        assert_eq!(Level::load(&file), None);
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn compares_against_the_first_time_the_best_run_got_there() {
    let section = section();
    assert_eq!((section.time_at(99), section.time_at(100)), (None, Some(0)));
    assert_eq!(section.time_at(110), Some(5));
    assert_eq!(section.time_at(120), Some(10));
    assert_eq!(section.time_at(130), Some(20));
    assert_eq!(section.time_at(141), None);
    assert_eq!(section.mario_at(12), Some((120, 50)));
    assert_eq!(section.mario_at(40), Some((140, 50)));
}

#[test]
fn pictures_are_plain_bitmaps() {
    let picture = section().picture();
    assert_eq!((&picture[..2], picture.len()), (&b"BM"[..], 54 + 2 * 12));
    assert_eq!(picture[54..57], [3, 2, 1]);
}

#[test]
fn edges_the_camera_never_showed_take_the_nearest_color() {
    let colors = [[0; 3], [5; 3], [6; 3], [0; 3]];
    let map = Section { width: 1, height: 4, colors: colors.to_vec(), flags: vec![0, SEEN, SEEN, 0], ..Section::default() };
    assert_eq!(map.filled_colors(), [[5; 3], [5; 3], [6; 3], [6; 3]]);
    let far = Section {
        height: 12,
        colors: [vec![[0; 3]; 11], vec![[9; 3]]].concat(),
        flags: [vec![0; 11], vec![SEEN]].concat(),
        ..map
    };
    assert_eq!(far.filled_colors(), far.colors);
}

fn run(total: u32, shift: i32) -> Level {
    let path = |from: u32, until: u32| {
        let step = |time: u32| Step { time, camera: (0, 0), mario: Some(((time - from) as i32 + shift, 50)) };
        (from..=until).step_by(4).map(step).collect::<Vec<_>>()
    };
    let sections = [(0, total / 2), (total / 2, total)];
    Level { total, sections: sections.map(|(from, until)| Section { path: path(from, until), ..Section::default() }).to_vec() }
}

#[test]
fn a_finished_run_can_be_raced_on_the_same_level() {
    let mut level = Level {
        total: 1000,
        sections: run(1000, 0)
            .sections
            .into_iter()
            .zip([section(), section()])
            .map(|(run, map)| Section { path: run.path, ..map })
            .collect(),
    };
    let faster = run(980, 5);
    assert!(faster.is_whole_run() && level.is_same_level(&faster));
    assert!(!level.is_same_level(&run(1400, 0)));
    let (before, picture) = (level.key(), level.sections[0].picture());
    level.follow_run(&faster);
    assert_eq!((level.total, level.key(), level.sections[0].picture()), (980, faster.key(), picture));
    assert_ne!(before, level.key());
    let mut lost = faster.clone();
    lost.sections[1].path.drain(10..80);
    assert!(!lost.is_whole_run());
    assert!(!Level { total: 1400, ..faster }.is_whole_run());
}

#[test]
fn a_regenerated_map_keeps_the_run_being_raced() {
    let (raced, mut latest) = (run(1000, 0), run(980, 5));
    for part in &mut latest.sections {
        *part = Section { path: std::mem::take(&mut part.path), ..section() };
    }
    let map = raced.regenerated(latest.clone()).unwrap();
    assert_eq!((map.total, map.run()), (1000, raced.clone()));
    assert_eq!(map.sections[0].picture(), latest.sections[0].picture());
    assert_eq!(raced.regenerated(run(1400, 0)), None);
}

#[test]
fn a_map_is_put_away_with_its_level_and_comes_back() {
    let home = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/put-away-test");
    let folder = home.join("data");
    drop(fs::remove_dir_all(&home));
    fs::create_dir_all(&folder).unwrap();
    let map = Level { total: 1000, sections: vec![section(), section()] };
    write_level(&folder, &map).unwrap();
    put_away(&folder, 1).unwrap();
    assert!(!folder.join(LEVEL).exists() && !home.join("overlay/level-1.bmp").exists());
    bring_back(&folder, 2).unwrap();
    assert!(!folder.join(LEVEL).exists() && level_file(&folder, 1).exists());
    put_away(&folder, 2).unwrap();
    bring_back(&folder, 1).unwrap();
    assert_eq!(Level::load(&folder.join(LEVEL)), Some(map));
    assert!(home.join("overlay/level-1.bmp").exists() && !level_file(&folder, 1).exists());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_unfinished_attempt_is_kept_and_fits_only_its_own_map() {
    let folder = std::env::temp_dir().join(format!("ninji-ended-{}", std::process::id()));
    let mut level = run(1000, 0);
    for section in &mut level.sections {
        section.width = 600;
    }
    let mut short = run(1000, 0);
    short.sections[1].path.clear();
    short.sections[0].path.truncate(20);
    save_ended(&folder, 3, &short).unwrap();
    assert_eq!(Message::read(&Message::kept(3)), Some(Message::Kept(3)));
    keep_ended(&folder, &folder, 3, 41).unwrap();
    assert_eq!(saved_runs(&folder), [41]);
    let kept = Level::load(&run_file(&folder, 41)).unwrap();
    assert_eq!(kept, short);
    assert!(level.holds(&kept) && !kept.is_whole_run());
    assert!(!level.holds(&run(1000, 200)));
    assert!(!level.holds(&run(1400, 0)));
    fs::remove_dir_all(folder).unwrap();
}
