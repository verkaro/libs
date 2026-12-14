//! The guard itself: gone when a test passes, read-only folders and all; kept when it fails; a
//! link never followed.

use std::os::unix::fs::symlink;

use super::*;

fn mode(p: &Path, mode: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn made_empty_and_removed() {
    let at;
    {
        let d = Scratch::new("scratch-made");
        at = d.path().to_path_buf();
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
        assert!(at.ends_with(format!("scratch-made-{}", std::process::id())));
        fs::write(d.join("a"), b"x").unwrap();
    }
    assert!(!at.exists());
}

#[test]
fn what_was_left_is_cleared() {
    let base = Scratch::new("scratch-cleared");
    let left = base.join(format!("one-{}", std::process::id()));
    fs::create_dir_all(left.join("old")).unwrap();
    mode(&left.join("old"), 0o500);
    let d = Scratch::under(&base, "one");
    assert_eq!(d.path(), left);
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
}

#[test]
fn read_only_folders_go_too() {
    let at;
    {
        let d = Scratch::new("scratch-read-only");
        at = d.path().to_path_buf();
        fs::create_dir_all(d.join("tree/inner")).unwrap();
        fs::write(d.join("tree/inner/file"), b"x").unwrap();
        mode(&d.join("tree/inner/file"), 0o400);
        mode(&d.join("tree/inner"), 0o500);
        mode(&d.join("tree"), 0o000);
    }
    assert!(!at.exists());
}

#[test]
fn kept_when_the_test_fails() {
    let base = Scratch::new("scratch-failed");
    let at = base.join(format!("one-{}", std::process::id()));
    let under = base.path().to_path_buf();
    let failed = std::thread::spawn(move || {
        let _d = Scratch::under(under, "one");
        panic!("a test failing, on purpose");
    });
    assert!(failed.join().is_err());
    assert!(at.is_dir());
}

#[test]
fn a_link_is_removed_and_never_followed() {
    let outside = Scratch::new("scratch-outside");
    let file = outside.join("file");
    fs::write(&file, b"mine").unwrap();
    fs::create_dir(outside.join("folder")).unwrap();
    mode(&outside.join("folder"), 0o500);
    let at;
    {
        let d = Scratch::new("scratch-links");
        at = d.path().to_path_buf();
        symlink(&file, d.join("to-file")).unwrap();
        symlink(outside.join("folder"), d.join("to-folder")).unwrap();
    }
    assert!(!at.exists());
    assert_eq!(fs::read(&file).unwrap(), b"mine");
    let kept = fs::metadata(outside.join("folder")).unwrap().permissions().mode();
    assert_eq!(kept & 0o777, 0o500, "a folder outside is left as it was");
}
