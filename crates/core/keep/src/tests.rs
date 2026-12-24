//! Each way of keeping, in a scratch folder: numbers given on, never over anything, never reused;
//! folders appearing only whole; saves replacing whole.

use core_scratch::Scratch;

use super::*;

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn create_new_refuses_a_file_there() {
    let d = Scratch::new("keep-create");
    let p = d.join("note.txt");
    create_new(&p).unwrap().write_all(b"first").unwrap();
    assert_eq!(create_new(&p).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&p).unwrap(), b"first");
}

#[test]
fn numbered_counts_on_from_the_highest() {
    let d = Scratch::new("keep-numbered");
    let (a, _) = numbered(&d, "bed", "wav").unwrap();
    let (b, _) = numbered(&d, "bed", "txt").unwrap();
    assert_eq!(a.file_name().unwrap(), "bed-001.wav");
    assert_eq!(b.file_name().unwrap(), "bed-002.txt");
    // A gap is never filled, and other stems don't count.
    fs::remove_file(&a).unwrap();
    fs::write(d.join("bedroom-009.wav"), b"").unwrap();
    fs::write(d.join("bed-1x.wav"), b"").unwrap();
    let (c, _) = numbered(&d, "bed", "wav").unwrap();
    assert_eq!(c.file_name().unwrap(), "bed-003.wav");
    // Past 999, four digits.
    fs::write(d.join("bed-999.wav"), b"").unwrap();
    let (e, _) = numbered(&d, "bed", "wav").unwrap();
    assert_eq!(e.file_name().unwrap(), "bed-1000.wav");
}

#[test]
fn a_part_is_hidden_until_it_has_its_number() {
    let d = Scratch::new("keep-part");
    // Its sidecar counts too, so the pair is never split.
    fs::write(d.join("door-004.json"), b"{}").unwrap();
    let (p, mut f) = Part::new(&d, "door", "wav").unwrap();
    f.write_all(b"half").unwrap();
    assert!(names(&d)[0].starts_with(&format!(".door.incomplete-{}-", std::process::id())));
    assert!(names(&d)[0].ends_with(".wav"));
    assert_eq!(names(&d).len(), 2);
    f.write_all(b" and half").unwrap();
    // Another takes the next number while this one's written.
    fs::write(d.join("door-005.wav"), b"other").unwrap();
    let to = p.finish().unwrap();
    assert_eq!(to, d.join("door-006.wav"));
    assert_eq!(fs::read(&to).unwrap(), b"half and half");
    assert_eq!(fs::read(d.join("door-005.wav")).unwrap(), b"other");
    assert_eq!(names(&d), ["door-004.json", "door-005.wav", "door-006.wav"]);
}

#[test]
fn a_part_dropped_unfinished_is_gone_and_takes_no_number() {
    let d = Scratch::new("keep-part-dropped");
    let (p, mut f) = Part::new(&d, "door", "wav").unwrap();
    f.write_all(b"half").unwrap();
    drop(p);
    assert!(names(&d).is_empty());
    let (p, _) = Part::new(&d, "door", "wav").unwrap();
    assert_eq!(p.finish().unwrap(), d.join("door-001.wav"));
    // One whose file has gone can't be finished, and says so.
    let (p, _) = Part::new(&d, "door", "wav").unwrap();
    fs::remove_file(p.path()).unwrap();
    assert_eq!(p.finish().unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(names(&d), ["door-001.wav"]);
    assert_eq!(Part::new(d.join("nowhere"), "door", "wav").unwrap_err().kind(), io::ErrorKind::NotFound);
}

#[test]
fn many_parts_of_one_name_at_once_each_get_a_number() {
    let d = Scratch::new("keep-part-many");
    std::thread::scope(|s| {
        for i in 0..16u8 {
            let d = &d;
            s.spawn(move || {
                let (p, mut f) = Part::new(d, "door", "wav").unwrap();
                f.write_all(&[i; 100]).unwrap();
                let to = p.finish().unwrap();
                assert_eq!(fs::read(to).unwrap(), [i; 100]);
            });
        }
    });
    let want: Vec<String> = (1..=16).map(|n| format!("door-{n:03}.wav")).collect();
    assert_eq!(names(&d), want);
}

#[test]
fn a_folder_appears_only_when_finished() {
    let d = Scratch::new("keep-folder");
    fs::create_dir(d.join("scene-004")).unwrap();
    let f = Folder::new(&d, "scene").unwrap();
    fs::write(f.path().join("mix.wav"), b"x").unwrap();
    assert_eq!(names(&d), [format!(".scene.incomplete-{}", std::process::id()), "scene-004".into()]);
    let to = f.finish().unwrap();
    assert_eq!(to, d.join("scene-005"));
    assert_eq!(names(&d), ["scene-004", "scene-005"]);
    assert_eq!(fs::read(to.join("mix.wav")).unwrap(), b"x");
}

#[test]
fn a_folder_dropped_unfinished_is_gone() {
    let d = Scratch::new("keep-dropped");
    {
        let f = Folder::new(&d, "scene").unwrap();
        fs::write(f.path().join("mix.wav"), b"x").unwrap();
    }
    assert!(names(&d).is_empty());
}

#[test]
fn rename_new_never_replaces() {
    let d = Scratch::new("keep-rename");
    let (a, b) = (d.join("a"), d.join("b"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    // rename(2) alone would put a over an empty b.
    assert_eq!(rename_new(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    fs::write(d.join("f"), b"1").unwrap();
    fs::write(d.join("g"), b"2").unwrap();
    assert_eq!(rename_new(d.join("f"), d.join("g")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(d.join("g")).unwrap(), b"2");
    rename_new(d.join("f"), d.join("h")).unwrap();
    assert_eq!(fs::read(d.join("h")).unwrap(), b"1");
}

#[test]
fn save_replaces_whole_and_leaves_nothing_beside() {
    let d = Scratch::new("keep-save");
    let p = d.join("scene.yaml");
    save(&p, b"seed: 1\n").unwrap();
    save(&p, b"seed: 4417\n").unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"seed: 4417\n");
    assert_eq!(names(&d), ["scene.yaml"]);
}

#[test]
fn a_failed_save_leaves_the_old() {
    let d = Scratch::new("keep-failed");
    let p = d.join("scene.yaml");
    save(&p, b"seed: 1\n").unwrap();
    // A folder in the way of the rename: the save fails, the old file stays, the new one's gone.
    let blocked = d.join("blocked");
    fs::create_dir_all(blocked.join("in-the-way")).unwrap();
    assert!(save(&blocked, b"x").is_err());
    assert_eq!(fs::read(&p).unwrap(), b"seed: 1\n");
    assert_eq!(names(&d), ["blocked", "scene.yaml"]);
}

#[test]
fn a_path_not_there_yet_has_the_one_it_will_have() {
    let d = Scratch::new("keep-to-be");
    let real = fs::canonicalize(&d).unwrap();
    fs::create_dir(d.join("stems")).unwrap();
    std::os::unix::fs::symlink(d.join("stems"), d.join("link")).unwrap();
    assert_eq!(canonical_to_be(d.join("stems")).unwrap(), real.join("stems"));
    assert_eq!(canonical_to_be(d.join("link/new/../new/./x")).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(canonical_to_be(d.join("link/./new/x/")).unwrap(), real.join("stems/new/x"));
    assert_eq!(canonical_to_be(d.join("stems/../out")).unwrap(), real.join("out"));
    let here = fs::canonicalize(".").unwrap();
    assert_eq!(canonical_to_be("nowhere/yet").unwrap(), here.join("nowhere/yet"));
    assert_eq!(canonical_to_be("").unwrap(), here);
    // Made, it's where it was said to be.
    fs::create_dir_all(d.join("link/./new/x/")).unwrap();
    assert_eq!(fs::canonicalize(d.join("link/new/x")).unwrap(), real.join("stems/new/x"));
}

#[test]
fn an_input_in_the_folder_written_to_is_found_however_its_said() {
    let d = Scratch::new("keep-inputs");
    for sub in ["stems/taped", "other"] {
        fs::create_dir_all(d.join(sub)).unwrap();
    }
    let (a, b) = (d.join("stems/a.wav"), d.join("other/b.wav"));
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();
    // A link to an original is the original, and its own folder isn't one.
    let link = d.join("other/link.wav");
    std::os::unix::fs::symlink(&a, &link).unwrap();
    std::os::unix::fs::symlink(d.join("stems"), d.join("same")).unwrap();
    let inputs = [a.clone(), b, link.clone()];
    for out in ["stems", "stems/", "stems/taped/..", "same", "other/../stems"] {
        assert_eq!(inputs_in(d.join(out), &inputs).unwrap(), [&a, &link], "{out}");
    }
    // A folder inside it is another folder, there or not.
    for out in ["stems/taped", "stems/new", "new"] {
        assert!(inputs_in(d.join(out), &inputs).unwrap().is_empty(), "{out}");
    }
    let e = inputs_in(d.join("out"), &[d.join("gone.wav")]).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
    assert!(e.to_string().contains("gone.wav"), "{e}");
}
