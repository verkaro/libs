use super::*;

fn from<'a>(files: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> io::Result<Vec<u8>> + 'a {
    |path| match files.iter().find(|f| f.0 == path) {
        Some(f) => Ok(f.1.as_bytes().to_vec()),
        None => Err(io::ErrorKind::NotFound.into()),
    }
}

/// The first file resolved, the rest there to be included.
fn whole(files: &[(&str, &str)]) -> Resolved {
    resolve(files[0].0, &from(files), Settings::default()).unwrap()
}

fn one(text: &str) -> Resolved {
    whole(&[("a.sfz", text)])
}

/// What's said of each region, in order.
fn said(r: &Resolved) -> Vec<String> {
    let each = |g| r.opcodes(g).map(|o| format!("{}={}", o.name, o.value)).collect::<Vec<_>>().join(" ");
    r.regions().iter().map(each).collect()
}

fn faults(r: &Resolved) -> Vec<String> {
    r.faults().iter().map(|f| f.problem.to_string()).collect()
}

/// Read with nothing wrong.
fn clean(text: &str) -> Vec<String> {
    let r = one(text);
    assert_eq!(faults(&r), [""; 0], "{text:?}");
    said(&r)
}

#[test]
fn a_region_has_what_every_header_over_it_says_nearest_last() {
    let text = "<global> a=1 b=1\n<master> b=2\n<group> b=3 c=3\n<region> b=4\n<region>\n\
                <master>\n<region> d=5\n<group> c=6\n<region>\n<global>\n<region>";
    let want = ["a=1 b=1 b=2 b=3 c=3 b=4", "a=1 b=1 b=2 b=3 c=3", "a=1 b=1 d=5", "a=1 b=1 c=6", ""];
    assert_eq!(clean(text), want);
    let r = one(text);
    let b: Vec<_> = r.regions().iter().map(|g| r.said(g, "b").map(|o| o.value.as_str())).collect();
    assert_eq!(b, [Some("4"), Some("3"), Some("1"), Some("1"), None]);
}

#[test]
fn opcodes_keep_their_order() {
    assert_eq!(
        clean("<region> key=72 lokey=70 <region> lokey=70 key=72"),
        ["key=72 lokey=70", "lokey=70 key=72"]
    );
}

/// pianola's first ask (`../pianola/Sfztidy.md`): it takes opcodes up one at a time, from here.
#[test]
fn what_no_player_here_reads_comes_through_with_its_place() {
    let text = "<control> set_cc64=0 label_cc64=Sustain pedal note_offset=-12\n<global> trigger=release\n\
                <group> on_locc64=64 nobody_wrote_this=yes\n<region> sample=a xfin_lovel=20\n  cutoff=900\n\
                <curve> curve_index=7 v000=0\n<effect> type=reverb\n<midi> x=1\n<sample> name=a base64data=QUJD\nRA==";
    let r = one(text);
    let g = &r.regions()[0];
    for (name, value, line, column) in [
        ("trigger", "release", 2, 10),
        ("on_locc64", "64", 3, 9),
        ("nobody_wrote_this", "yes", 3, 22),
        ("xfin_lovel", "20", 4, 19),
        ("cutoff", "900", 5, 3),
    ] {
        let o = r.said(g, name).unwrap();
        assert_eq!((o.value.as_str(), r.place(o.at)), (value, Place { line, column }), "{name}");
    }
    let aside: Vec<(&str, Vec<(&str, &str)>)> = r.heads()[1..]
        .iter()
        .filter(|h| !matches!(h.name.as_deref(), Some("global" | "group" | "region")))
        .map(|h| {
            let opcodes = h.opcodes.iter().map(|o| (o.name.as_str(), o.value.as_str()));
            (h.name.as_deref().unwrap(), opcodes.collect())
        })
        .collect();
    assert_eq!(
        aside,
        [
            ("control", vec![("set_cc64", "0"), ("label_cc64", "Sustain pedal"), ("note_offset", "-12")]),
            ("curve", vec![("curve_index", "7"), ("v000", "0")]),
            ("effect", vec![("type", "reverb")]),
            ("midi", vec![("x", "1")]),
            ("sample", vec![("name", "a"), ("base64data", "QUJD\nRA==")]),
        ]
    );
    // None of them holds over a region that follows.
    assert_eq!(clean("<effect> a=1 <region> b=2"), ["b=2"]);
}

#[test]
fn another_name_for_an_opcode_is_that_opcode_and_a_second_filter_is_not_the_first() {
    let r = one("<group> loop_start=1 cutoff=100 on_locc1=5 on_locc2=6\n<region> loopstart=2 cutoff2=200");
    let g = &r.regions()[0];
    let value = |name| r.said(g, name).map(|o| o.value.as_str());
    assert_eq!((value("loop_start"), value("loopstart")), (Some("2"), Some("2")));
    assert_eq!((value("cutoff"), value("cutoff2")), (Some("100"), Some("200")));
    assert_eq!((value("on_locc1"), value("on_locc2"), value("on_locc3")), (Some("5"), Some("6"), None));
}

#[test]
fn an_include_is_pasted_and_its_path_is_from_the_first_files_folder() {
    let r = whole(&[
        ("a.sfz", "<group> a=1\n#include \"maps\\low.sfz\"\nc=3\n#include \"maps/low.sfz\""),
        ("maps/low.sfz", "in=group <region> b=2 #include \"maps/deep.sfz\""),
        ("maps/deep.sfz", "d=4"),
        ("maps/maps/deep.sfz", "wrong=1"),
    ]);
    assert_eq!(faults(&r), [""; 0]);
    // The second pasting is read again from where it is, so its first opcode is the region's.
    assert_eq!(said(&r), ["a=1 in=group b=2 d=4 c=3 in=group", "a=1 in=group b=2 d=4"]);
    assert_eq!((r.files().len(), r.pastes().len()), (3, 5));
    let d = r.said(&r.regions()[1], "d").unwrap();
    let place = |at| (r.file(at).path.as_str(), r.place(at).line);
    assert_eq!(place(d.at), ("maps/deep.sfz", 1));
    let through: Vec<_> = r.includes(d.at).map(place).collect();
    assert_eq!(through, [("maps/low.sfz", 1), ("a.sfz", 4)]);
}

#[test]
fn a_file_that_is_missing_or_includes_itself_is_named_and_the_rest_is_read() {
    let r = whole(&[
        ("a.sfz", "#include \"b.sfz\"\n#include \"gone.sfz\"\n<region> a=1"),
        ("b.sfz", "<region> b=1\n#include \"./c.sfz\""),
        ("./c.sfz", "\n#include \"x/../b.sfz\"\nc=1"),
    ]);
    assert_eq!(said(&r), ["b=1 c=1", "a=1"]);
    assert_eq!(
        faults(&r),
        [
            "a file includes itself: b.sfz, then ./c.sfz, then b.sfz",
            "can't include gone.sfz: there's no such file"
        ]
    );
    assert_eq!(r.file(r.faults()[0].at).path, "./c.sfz");
    assert_eq!(r.place(r.faults()[0].at).line, 2);
    let itself = whole(&[("a.sfz", "#include \"a.sfz\"<region>")]);
    assert_eq!(faults(&itself), ["a file includes itself: a.sfz, then a.sfz"]);
    assert_eq!(itself.regions().len(), 1);
}

#[test]
fn files_that_include_without_end_are_stopped() {
    // Each the next, for ever; then each the next twice, which is 2^30 of them.
    let next = |path: &str| path[..path.len() - 4].parse::<u32>().unwrap() + 1;
    let deep = |path: &str| Ok(format!("#include \"{}.sfz\"", next(path)).into_bytes());
    let r = resolve("0.sfz", &deep, Settings::default()).unwrap();
    assert_eq!((r.pastes().len(), faults(&r)), (32, vec!["too many files include files".to_string()]));
    let wide = |path: &str| match next(path) {
        31 => Ok(Vec::new()),
        n => Ok(format!("#include \"{n}.sfz\"\n#include \"{n}.sfz\"").into_bytes()),
    };
    let r = resolve("0.sfz", &wide, Settings::default()).unwrap();
    assert_eq!(r.pastes().len(), PASTES);
}

#[test]
fn a_dollar_takes_the_shortest_name_defined() {
    assert_eq!(clean("#define $KEY 60\n#define $KEYSW 24\n<region> a=$KEYSW b=$KEY"), ["a=60SW b=60"]);
    assert_eq!(clean("#define $KEYSW 24\n<region> a=$KEYSW\n#define $KEY 60\nb=$KEYSW"), ["a=24 b=60SW"]);
    assert_eq!(clean("#define $A x\n#define $B y\n<region> a=$A$B-$Az"), ["a=xy-xz"]);
}

#[test]
fn a_define_holds_from_its_line_through_the_files_after() {
    let r = whole(&[
        ("a.sfz", "<region> a=$K\n#include \"keys.sfz\"\n<region> a=$K\n#define $K 2\n#include \"use.sfz\""),
        ("keys.sfz", "#define $K 1"),
        ("use.sfz", "<region> a=$K"),
    ]);
    assert_eq!(said(&r), ["a=", "a=1", "a=2"]);
    assert_eq!(faults(&r), ["$K isn't defined here"]);
    let uses: Vec<_> = r.defines().iter().map(|d| (d.value.as_str(), d.before, d.uses)).collect();
    assert_eq!(uses, [("1", None, 1), ("2", Some(0), 1)]);
    let o = r.said(&r.regions()[2], "a").unwrap();
    assert_eq!(o.through, [1]);
    assert_eq!(r.file(o.at).tree.text(o.value_at), "$K");
}

#[test]
fn a_name_defined_again_may_add_to_itself_and_others_wait_to_be_used() {
    assert_eq!(clean("#define $X a\n#define $X $X-b\n#define $X $X$X\n<region> v=$X"), ["v=a-ba-b"]);
    // $Y is looked up where $X is used, not where it's defined.
    assert_eq!(clean("#define $Y 1\n#define $X $Y\n#define $Y 2\n<region> v=$X"), ["v=2"]);
    assert_eq!(clean("#define $X 0\n#define $Y 1\n#define $X $Y\n#define $Y 2\n<region> v=$X"), ["v=2"]);
}

#[test]
fn a_variable_may_be_a_name_a_header_a_path_or_whole_opcodes() {
    assert_eq!(clean("#define $CC 7\n<region> on_locc$CC=1"), ["on_locc7=1"]);
    assert_eq!(clean("#define $H region\n<$H> a=1"), ["a=1"]);
    assert_eq!(clean("#define $H <region>\n$H a=1"), ["a=1"]);
    assert_eq!(clean("#define $O b=2\n<region> a=1 2 $O c=3\n$O"), ["a=1 2 b=2 c=3 b=2"]);
    assert_eq!(clean("#define $H <region>\n<group> a=x$H b=1"), ["a=x b=1"]);
    // What's after it on the line goes on from it.
    assert_eq!(clean("#define $O a=one\n<region> $O two b=3 // c"), ["a=one two b=3"]);
    let r = whole(&[("a.sfz", "#define $D maps\n#include \"$D/b.sfz\""), ("maps/b.sfz", "<region> a=1")]);
    assert_eq!((said(&r), faults(&r)), (vec!["a=1".to_string()], vec![]));
    // It isn't looked for where it means nothing.
    assert_eq!(clean("<region> a=1 // $NO\n/* $NO */ base64data=a$NO"), ["a=1 base64data=a$NO"]);
}

#[test]
fn a_variable_that_cannot_be_put_in_is_a_fault_and_the_rest_is_kept() {
    for (text, want, fault) in [
        ("<region> a=x$NO-y b=1", "a=x-y b=1", "$NO isn't defined here"),
        ("<region> a=5$ b=1", "a=5 b=1", "a $ with no name after it"),
        ("#define $X $X-b\n<region> a=$X b=1", "a= b=1", "$X is defined by itself"),
        ("#define $X $Y\n#define $Y $X$X\n<region> a=1$X", "a=1", "$X is defined by itself"),
        ("#define $X y=<\n<region> a=1 $X", "a=1 y=", "a header isn't closed: no > on its line"),
    ] {
        let r = one(text);
        assert_eq!(said(&r)[0], want, "{text:?}");
        assert_eq!(faults(&r), [fault], "{text:?}");
    }
    // Each ten of the last: a thousand million bytes, if it were let.
    let mut text = "#define $V0 xxxxxxxxxx\n".to_string();
    for i in 1..9 {
        text += &format!("#define $V{i} {}\n", format!("$V{}", i - 1).repeat(10));
    }
    let r = one(&(text + "<region> a=$V8 b=1"));
    assert_eq!(faults(&r).len(), 1);
    assert!(faults(&r)[0].contains("too long"), "{:?}", faults(&r));
}

#[test]
fn default_path_is_put_in_front_and_a_new_control_forgets_it_or_not() {
    let text = "<control> default_path=../a\\b_\n<global> sample=c\\d.wav\n<region>\n<region> sample=*sine\n\
                <control> note_offset=1\n<region>\n<control> default_path=\n<region>";
    let samples = |control_resets_path| {
        let r = resolve("a", &from(&[("a", text)]), Settings { control_resets_path }).unwrap();
        r.regions().iter().map(|g| r.sample(g).unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(samples(true), ["../a/b_c/d.wav", "*sine", "c/d.wav", "c/d.wav"]);
    assert_eq!(samples(false), ["../a/b_c/d.wav", "*sine", "../a/b_c/d.wav", "c/d.wav"]);
}

/// As text these two are the same, `caf\u{fffd}`, and neither is a file.
#[test]
fn a_path_that_is_not_utf8_is_kept_in_bytes() {
    let dir = core_scratch::Scratch::new("sfz-latin1");
    let write = |name: &[u8], text: &[u8]| std::fs::write(dir.join(as_path(name)), text).unwrap();
    write(
        b"a.sfz",
        b"<control> default_path=\xe0\\\n#define $E \xe9\n#include \"caf\xe9.sfz\"\n#include \"caf\xe8.sfz\"\n\
          <region> sample=c$E.wav\n<region> sample=\xc3\xa9.wav",
    );
    write(b"caf\xe9.sfz", b"<region> sample=acute");
    write(b"caf\xe8.sfz", b"<region> sample=grave");
    let r = resolve("a.sfz", &Folder(dir.to_path_buf()), Settings::default()).unwrap();
    assert_eq!(faults(&r), [""; 0]);
    let samples: Vec<_> = r.regions().iter().map(|g| r.sample_bytes(g).unwrap()).collect();
    assert_eq!(samples, [&b"\xe0/acute"[..], b"\xe0/grave", b"\xe0/c\xe9.wav", b"\xe0/\xc3\xa9.wav"]);
    assert_eq!(r.sample(&r.regions()[2]).unwrap(), "\u{fffd}/c\u{fffd}.wav");
    let sample = |i: usize| r.said(&r.regions()[i], "sample").unwrap();
    assert_eq!((sample(2).bytes(), sample(3).bytes()), (&b"c\xe9.wav"[..], "é.wav".as_bytes()));
    // From memory, where names are text, it isn't there.
    let text = |p: &str| if p == "a" { Ok(b"#include \"\xe9\"".to_vec()) } else { Ok(Vec::new()) };
    let r = resolve("a", &text, Settings::default()).unwrap();
    assert_eq!(faults(&r), ["can't include \u{fffd}: there's no such file"]);
}

#[test]
fn a_header_that_will_not_read_keeps_its_opcodes_from_the_one_before() {
    let r = one("z=0\n<region> a=1\n<regi on> b=2\n<region> c=3");
    assert_eq!(said(&r), ["a=1", "c=3"]);
    let heads: Vec<_> = r.heads().iter().map(|h| (h.name.as_deref(), h.opcodes.len())).collect();
    assert_eq!(heads, [(None, 1), (Some("region"), 1), (None, 1), (Some("region"), 1)]);
    assert_eq!(r.faults().len(), 1);
}

#[test]
fn a_first_file_that_is_not_there_is_an_error() {
    let e = resolve("a.sfz", &from(&[]), Settings::default()).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
}

/// Pieces of SFZ in no order, in three files that include each other.
#[test]
fn nothing_stops_it() {
    const PIECES: [&str; 26] = [
        "<region>",
        "<group",
        "<",
        ">",
        "=",
        "a=1",
        "key=$A",
        "$A",
        "$AB",
        "$",
        "#define $A ",
        "#define $AB ",
        "#define $B $A",
        "$B",
        "#include \"0\"",
        "#include \"1\"",
        "#include \"2\"",
        "#include \"$A\"",
        "\"",
        "//",
        "/*",
        "*/",
        " ",
        "\n",
        "base64data=",
        "é",
    ];
    let runs = if std::env::var_os("FAMILY_SLOW").is_some() { 200_000 } else { 10_000 };
    for seed in 0..runs {
        let below = |k: u64, n: usize| (core_rng::draw(seed, k, 0, 0) * n as f64) as usize;
        let mut files = [String::new(), String::new(), String::new()];
        for k in 0..below(0, 40) as u64 {
            files[k as usize % 3] += PIECES[below(k + 1, PIECES.len())];
        }
        let there = [("0", files[0].as_str()), ("1", files[1].as_str()), ("2", files[2].as_str())];
        let r = whole(&there);
        // Every place it gives is in the file it names.
        for o in r.heads().iter().flat_map(|h| &h.opcodes) {
            let tree = &r.file(o.at).tree;
            assert!(o.at.span.start <= o.name_at.start && o.value_at.end <= o.at.span.end, "{there:?}");
            assert!(!tree.text(o.at.span).is_empty() && r.place(o.at).line > 0);
        }
        assert_eq!(
            r.regions().len(),
            r.heads().iter().filter(|h| h.name.as_deref() == Some("region")).count()
        );
    }
}

/// Every SFZ in the folder `SFZTIDY_CORPUS` names that no other there includes. Counted, not judged:
/// a fault may be the file's.
#[test]
fn the_corpus_is_put_together() {
    let Some(folder) = std::env::var_os("SFZTIDY_CORPUS") else {
        eprintln!("skipped: set SFZTIDY_CORPUS to a folder of SFZ files to run it");
        return;
    };
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::from(folder)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz")) {
                files.push(path);
            }
        }
    }
    let (mut read, mut included) = (Vec::new(), std::collections::HashSet::new());
    for path in &files {
        let folder = path.parent().unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        let r = resolve(&name, &Folder(folder.into()), Settings::default()).unwrap();
        included.extend(r.files()[1..].iter().map(|f| folder.join(&f.path).canonicalize().unwrap()));
        read.push((r.regions().len(), faults(&r)));
    }
    let (mut roots, mut regions) = (0, 0);
    for (path, (n, faults)) in files.iter().zip(&read) {
        if !included.contains(&path.canonicalize().unwrap()) {
            roots += 1;
            regions += n;
            if let Some(first) = faults.first() {
                eprintln!("{}: {} faults, the first: {first}", path.display(), faults.len());
            }
        }
    }
    eprintln!("{} files, {roots} included by none, {regions} regions in those", files.len());
    assert!(roots > 0);
}
