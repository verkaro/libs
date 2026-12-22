use super::*;

fn s(h: &str, o: &[(&str, &str)]) -> Section {
    Section { header: h.into(), opcodes: o.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
}

#[test]
fn text_exact() {
    let sfz = Sfz {
        comments: vec![
            "00 Piano: a Casio LK-110's tone 00, sampled by dexter-like110 0.1.0, 2026-11-04".into(),
            "auto; 61 keys of 88; reference C4".into(),
        ],
        sections: vec![
            s("control", &[("default_path", "samples/")]),
            s("global", &[("volume", "6.4"), ("ampeg_release", "0.35")]),
            s(
                "region",
                &[
                    ("sample", "060_C4.wav"),
                    ("lokey", "60"),
                    ("hikey", "60"),
                    ("pitch_keycenter", "60"),
                    ("tune", "-2"),
                    ("loop_mode", "no_loop"),
                ],
            ),
            s("empty", &[]),
        ],
    };
    let want = "// 00 Piano: a Casio LK-110's tone 00, sampled by dexter-like110 0.1.0, 2026-11-04\n\
                // auto; 61 keys of 88; reference C4\n\
                <control> default_path=samples/\n\
                <global> volume=6.4 ampeg_release=0.35\n\
                <region> sample=060_C4.wav lokey=60 hikey=60 pitch_keycenter=60 tune=-2 loop_mode=no_loop\n\
                <empty>\n";
    assert_eq!(sfz.to_text().unwrap(), want);
}

#[test]
fn invalid() {
    let one = |sec: Section| Sfz { comments: vec![], sections: vec![sec] }.to_text();
    assert!(matches!(one(s("region", &[("sample", "a\nb")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("region", &[("sample", "")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("region", &[("sample", "a//b")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("region", &[("sample", "a<b")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("region", &[("sample", "a=b")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("region", &[("sample", "é")])), Err(Invalid::Value(_))));
    assert!(matches!(one(s("Region", &[])), Err(Invalid::Header(_))));
    assert!(matches!(one(s("", &[])), Err(Invalid::Header(_))));
    assert!(matches!(one(s("region", &[("Sample", "a")])), Err(Invalid::Opcode(_))));
    assert!(matches!(one(s("region", &[("", "a")])), Err(Invalid::Opcode(_))));
    let c = Sfz { comments: vec!["a\nb".into()], sections: vec![] };
    assert!(c.to_text().is_err());
}

fn one(opcodes: &str) -> Region {
    instrument(&format!("<region> sample=a.wav {opcodes}"), Unknown::Refuse).unwrap().regions.remove(0)
}

fn refused(text: &str) -> Unread {
    instrument(text, Unknown::Refuse).unwrap_err()
}

#[test]
fn what_is_written_reads_back() {
    let sfz = Sfz {
        comments: vec!["a bank".into(), "  indented /* not a block */".into()],
        sections: vec![
            s("control", &[("default_path", "samples/")]),
            s("global", &[("volume", "6.4")]),
            s("region", &[("sample", "02 Piano/060 C4.wav"), ("lokey", "60"), ("loop_mode", "no_loop")]),
            s("empty", &[]),
        ],
    };
    assert_eq!(parse(&sfz.to_text().unwrap()).unwrap(), sfz);
}

#[test]
fn headers_and_comments_anywhere_and_a_path_with_spaces() {
    let text = "/* one\n two */ <region>sample=a b.wav key=36 <region> sample=c\\d.wav // said\n";
    let i = instrument(text, Unknown::Refuse).unwrap();
    assert_eq!(i.comments, ["said"]);
    assert_eq!(i.regions.len(), 2);
    assert_eq!((i.regions[0].sample.as_str(), i.regions[0].line), ("a b.wav", 2));
    assert_eq!(i.regions[1].sample, "c/d.wav");
}

#[test]
fn the_nearest_header_wins_and_a_new_one_clears_those_under_it() {
    let text = "<control> default_path=k/\n<global> volume=-1 tune=1\n<master> volume=-2\n<group> volume=-3\n\
                <region> sample=a volume=-4\n<region> sample=b\n<master>\n<region> sample=c\n\
                <group> volume=-5\n<region> sample=d\n<global>\n<region> sample=e";
    let i = instrument(text, Unknown::Refuse).unwrap();
    let said: Vec<(&str, f64, i32)> =
        i.regions.iter().map(|r| (r.sample.as_str(), r.volume, r.tune)).collect();
    assert_eq!(
        said,
        [("k/a", -4.0, 1), ("k/b", -3.0, 1), ("k/c", -1.0, 1), ("k/d", -5.0, 1), ("k/e", 0.0, 0)]
    );
}

#[test]
fn the_defaults_are_the_specs() {
    let want = Region { line: 1, sample: "a.wav".into(), ..Region::default() };
    let r = one("");
    assert_eq!(r, want);
    assert_eq!((r.lokey, r.hikey, r.pitch_keycenter, r.pitch_keytrack), (0, 127, 60, 100));
    assert_eq!((r.lovel, r.hivel, r.amp_veltrack, r.seq_length, r.seq_position), (1, 127, 100.0, 1, 1));
    assert_eq!(
        (r.lorand, r.hirand, r.group, r.off_by, r.off_mode, r.off_time),
        (0.0, 1.0, 0, None, OffMode::Fast, 0.006)
    );
    assert_eq!(
        (r.ampeg_attack, r.ampeg_hold, r.ampeg_decay, r.ampeg_sustain, r.ampeg_release),
        (0.0, 0.0, 0.0, 100.0, 0.001)
    );
    assert_eq!((r.loop_mode, r.end, r.offset), (LoopMode::NoLoop, None, 0));
}

#[test]
fn each_opcode_is_read() {
    for (said, key) in
        [("c4", 60), ("C#4", 61), ("db4", 61), ("b3", 59), ("bb3", 58), ("c-1", 0), ("g9", 127)]
    {
        assert_eq!(one(&format!("key={said}")).lokey, key, "{said}");
    }
    let r = one("key=38 pitch_keytrack=0 tune=-50 transpose=2 volume=-6 pan=40 amp_veltrack=-20 \
                 amp_velcurve_100=0.5 amp_velcurve_1=0.1 lovel=10 hivel=90 seq_length=3 seq_position=0 \
                 lorand=0.25 hirand=0.5 group=4 off_by=5 off_mode=time off_time=0.1 offset=7 end=-1 \
                 loop_mode=loop_sustain loop_start=2 loop_end=9 ampeg_attack=1 ampeg_hold=2 ampeg_decay=3 \
                 ampeg_sustain=4 ampeg_release=5 output=2 trigger=attack");
    assert_eq!(
        (r.lokey, r.hikey, r.pitch_keycenter, r.pitch_keytrack, r.tune, r.transpose),
        (38, 38, 38, 0, -50, 2)
    );
    assert_eq!((r.volume, r.pan, r.amp_veltrack, r.lovel, r.hivel), (-6.0, 40.0, -20.0, 10, 90));
    assert_eq!(r.amp_velcurve, [(1, 0.1), (100, 0.5)]);
    assert_eq!((r.seq_length, r.seq_position, r.lorand, r.hirand), (3, 1, 0.25, 0.5));
    assert_eq!(
        (r.group, r.off_by, r.off_mode, r.off_time, r.offset, r.end),
        (4, Some(5), OffMode::Time, 0.1, 7, Some(-1))
    );
    assert_eq!((r.loop_mode, r.loop_start, r.loop_end, r.output), (LoopMode::Sustain, Some(2), Some(9), 2));
    assert_eq!(
        (r.ampeg_attack, r.ampeg_hold, r.ampeg_decay, r.ampeg_sustain, r.ampeg_release),
        (1.0, 2.0, 3.0, 4.0, 5.0)
    );
}

#[test]
fn every_refusal_names_its_line() {
    for (text, line, word) in [
        ("<region> sample=a\n cutoff=100", 2, "cutoff"),
        ("<curve> v000=1", 1, "<curve>"),
        ("sample=a", 1, "before any header"),
        ("<region>\n lokey=200 sample=a", 2, "lokey"),
        ("<region> sample=a\n\n volume=7", 3, "volume"),
        ("<region> sample=a trigger=release", 1, "trigger"),
        ("<region> key=36", 1, "no sample"),
        ("<region> sample=a lokey=5 hikey=4", 1, "over its high"),
        ("<region> sample=a loop_start=5 loop_end=4", 1, "loop_end"),
        ("<region> sample=a\n#include \"b.sfz\"", 2, "b.sfz"),
        ("<region> sample=$X", 1, "$X"),
        ("<region sample=a", 1, "header"),
        ("<region> sample=a key=", 1, "no value"),
        ("<region> sample=a key=36 rubbish", 1, "rubbish"),
        ("\n/* open", 2, "never closed"),
    ] {
        let e = refused(text);
        assert_eq!(e.line, line, "{text}: {e}");
        assert!(e.what.contains(word), "{text}: {e}");
    }
}

#[test]
fn what_is_passed_over_is_listed_once() {
    let text = "<global> cutoff=100\n<region> sample=a\n<region> sample=b fil_type=lpf_2p\n<curve> v000=1";
    let i = instrument(text, Unknown::PassOver).unwrap();
    assert_eq!(i.regions.len(), 2);
    let want = [(1, "cutoff".to_string()), (3, "fil_type".into()), (4, "<curve>".into())];
    assert_eq!(i.passed, want);
    // A release sample is never played as a hit.
    assert!(instrument("<region> sample=a trigger=release", Unknown::PassOver).is_err());
}

#[test]
fn defines_and_spaced_values_are_read() {
    let text = "<control> label_cc27=Release vol\n#define $K 36\n<region> sample=a b.wav key=$K lokey=$K";
    let i = instrument(text, Unknown::PassOver).unwrap();
    assert_eq!((i.regions[0].sample.as_str(), i.regions[0].lokey), ("a b.wav", 36));
    assert_eq!(i.passed, [(1, "label_cc27".to_string())]);
    // The writer's own shape has no place for them.
    assert_eq!(parse("#define $K 36").unwrap_err().line, 1);
    assert_eq!(parse("\n<region> key=$K").unwrap_err().line, 2);
    assert_eq!(parse("<region> a=b c").unwrap().sections, [s("region", &[("a", "b c")])]);
}

#[test]
fn what_is_passed_over_in_a_file_pasted_twice_is_listed_once() {
    let read = |path: &str| match path {
        "kit" => Ok(b"<region> sample=a\n#include \"b\"\n<region> sample=c\n#include \"b\"".to_vec()),
        _ => Ok(b"cutoff=100\ncutoff=200".to_vec()),
    };
    let i = instrument_in("kit", &read, Unknown::PassOver).unwrap();
    assert_eq!(i.passed, [(1, "cutoff (b)".to_string()), (2, "cutoff (b)".into())]);
}

#[test]
fn a_sample_that_is_not_utf8_has_its_own_path() {
    use std::os::unix::ffi::OsStrExt;
    let read = |_: &str| Ok(b"<region> sample=caf\xe9.wav\n<region> sample=a.wav".to_vec());
    let i = instrument_in("kit", &read, Unknown::Refuse).unwrap();
    assert_eq!(i.regions[0].path().as_os_str().as_bytes(), b"caf\xe9.wav");
    assert_eq!((i.regions[0].sample.as_str(), &i.regions[1].sample_raw), ("caf\u{fffd}.wav", &None));
    assert_eq!(i.regions[1].path(), std::path::Path::new("a.wav"));
}

#[test]
fn an_included_file_is_read_and_named() {
    let low = |more: &str| {
        let low = format!("\n<region> sample=low.wav cutoff=9 {more}");
        let read = move |path: &str| match path {
            "kit.sfz" => Ok(b"// a kit\n<group> hikey=48\n#include \"maps/low.sfz\"".to_vec()),
            "maps/low.sfz" => Ok(low.as_bytes().to_vec()),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        };
        instrument_in("kit.sfz", &read, Unknown::PassOver)
    };
    let i = low("lokey=40").unwrap();
    assert_eq!((i.regions[0].lokey, i.regions[0].hikey, i.regions[0].line), (40, 48, 2));
    assert_eq!(
        (i.comments, i.passed),
        (vec!["a kit".to_string()], vec![(2, "cutoff (maps/low.sfz)".into())])
    );
    let e = low("lokey=60").unwrap_err().to_string();
    assert_eq!(e, "line 2: a region no note can reach: its low is over its high (maps/low.sfz)");
    let gone = |_: &str| Err(std::io::ErrorKind::NotFound.into());
    assert!(matches!(instrument_in("kit.sfz", &gone, Unknown::Refuse), Err(Refused::File(_))));
}

#[test]
fn a_key_is_read_by_number_or_name() {
    let read = ["60", "c4", "C4", "c#4", "db4", "c-1", "g9"].map(crate::key);
    assert_eq!(read, [Some(60), Some(60), Some(60), Some(61), Some(61), Some(0), Some(127)]);
    assert_eq!(["-1", "128", "g#9", "h4", ""].map(crate::key), [None; 5]);
}
