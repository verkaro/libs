use super::*;
use crate::syntax::{Kind, Tree};

fn get(name: &str) -> Found {
    find(name).unwrap_or_else(|| panic!("{name} isn't found"))
}

#[test]
fn a_name_is_found_with_its_numbers() {
    for (name, want, numbers) in [
        ("sample", "sample", [None; 3]),
        ("ampeg_attack_oncc73", "ampeg_attack_onccN", [Some(73), None, None]),
        ("locc1", "loccN", [Some(1), None, None]),
        ("eg01_time3_oncc7", "egN_timeX_onccY", [Some(1), Some(3), Some(7)]),
        ("lfo2_eq3bw_smoothcc100", "lfoN_eqXbw_smoothccY", [Some(2), Some(3), Some(100)]),
        ("v064", "vNNN", [Some(64), None, None]),
        ("var01_mod", "varNN_mod", [Some(1), None, None]),
        ("var01_cutoff2", "varNN_cutoff2", [Some(1), None, None]),
        ("var01_eq2gain", "varNN_eqXgain", [Some(1), Some(2), None]),
        ("rt_decay2_time", "rt_decayN_time", [Some(2), None, None]),
        // A number that's part of the name isn't one of its numbers.
        ("cutoff2", "cutoff2", [None; 3]),
        ("cutoff2_cc74", "cutoff2_ccN", [Some(74), None, None]),
        ("eq1_vel2freq", "eqN_vel2freq", [Some(1), None, None]),
        ("ampeg_vel2attack", "ampeg_vel2attack", [None; 3]),
        ("amplitude_mod", "amplitude_mod", [None; 3]),
        ("hint_ram_based", "hint_*", [None; 3]),
        ("hint_a1", "hint_*", [None; 3]),
        ("hint_1", "hint_*", [None; 3]),
    ] {
        let found = get(name);
        assert_eq!((found.opcode.name, found.numbers), (want, numbers), "{name}");
    }
}

#[test]
fn what_is_not_documented_is_not_found() {
    for name in [
        "",
        "ampeg_atack",
        "Sample",
        "locc",
        "loccx",
        "locc1x",
        "locc-1",
        // As the documentation writes it, which no file does.
        "loccN",
        "varNN_mod",
        "hint_",
        "hint_*",
        "cutoff3",
        "eg1_time2_oncc3_oncc4",
        "7",
        "é1",
        "1é",
        "cutoff_ccé1",
        // Past any number that means something.
        "locc99999999999",
        "#define",
    ] {
        assert_eq!(find(name), None, "{name:?}");
    }
}

/// So no name is taken for another's, and the table's in the order `find` counts on.
#[test]
fn every_row_is_found_as_itself() {
    assert!(OPCODES.windows(2).all(|w| w[0].name < w[1].name));
    for o in OPCODES {
        for with in [["1", "2", "3"], ["2", "2", "2"], ["01", "10", "127"], ["000", "0", "0"]] {
            let (mut name, mut last, mut n) = (String::new(), ' ', 0);
            for c in o.name.chars() {
                match c {
                    'N' | 'X' | 'Y' if c != last => {
                        name.push_str(with[n]);
                        n += 1;
                    }
                    'N' | 'X' | 'Y' => {}
                    '*' => name.push_str("any"),
                    c => name.push(c),
                }
                last = c;
            }
            let found = get(&name);
            assert_eq!(found.opcode.name, o.name, "{name}");
            assert_eq!(found.numbers.iter().flatten().count(), n, "{name}");
        }
    }
}

#[test]
fn another_word_leads_to_its_opcode() {
    for (name, want) in [
        ("loopend", "loop_end"),
        ("offby", "off_by"),
        ("pitch", "tune"),
        ("volume_cc7", "gain_ccN"),
        ("start_locc64", "on_loccN"),
        ("amp_attack", "ampeg_attack"),
    ] {
        let o = get(name).opcode;
        assert_eq!((o.of, o.main().name), (Some(want), want));
        assert_eq!(o.value, o.main().value, "{name}");
    }
    assert!(get("amp_attack").opcode.deprecated && !get("ampeg_attack").opcode.deprecated);
    for o in OPCODES {
        let main = o.main();
        assert_eq!(main.of, None, "{}", o.name);
        assert_eq!(o.of.is_some(), main.name != o.name, "{}", o.name);
    }
}

/// Upstream lists each as another word for the first one's. Taken so, a region's second filter
/// would write over its first.
#[test]
fn a_second_filter_and_a_second_wave_are_not_the_first() {
    for name in [
        "cutoff2",
        "resonance2",
        "fil2_type",
        "fil2_gain",
        "fil2_keycenter",
        "fil2_keytrack",
        "fil2_veltrack",
        "fil2_mode",
        "cutoff2_random",
        "lfo1_cutoff2",
        "lfo1_resonance2",
        "lfo1_wave2",
        "lfo1_ratio2",
        "lfo1_offset2",
        "lfo1_scale2",
    ] {
        assert_eq!(get(name).opcode.of, None, "{name}");
    }
    // It takes what the first does, all the same.
    assert_eq!(get("cutoff2").opcode.value, get("cutoff").opcode.value);
    assert_eq!(get("fil2_type").opcode.value, get("fil_type").opcode.value);
}

#[test]
fn the_overlay_is_in_the_table() {
    let v = |name| get(name).opcode.value;
    let (low, zero) = (Some(Bound::Number(-1.0)), Some(Bound::Number(0.0)));
    assert_eq!((v("lovel").min, v("hivel").min), (zero, zero));
    assert_eq!(v("end").min, low);
    for name in ["key", "lokey", "hikey"] {
        assert_eq!((v(name).kind, v(name).min), (Some(Type::Key), low), "{name}");
    }
    assert_eq!((v("sw_last").kind, v("sw_last").default), (Some(Type::Key), Some(Preset::Number(-1.0))));
    assert_eq!((v("pitch_keycenter").kind, v("pitch_keycenter").also), (Some(Type::Key), &["sample"][..]));
    assert_eq!(v("cutoff").max, Some(Bound::HalfRate));
    assert_eq!(v("eq2_freq").default, Some(Preset::Each(&[50.0, 500.0, 5000.0])));
    assert!(matches!(v("loop_mode").default, Some(Preset::Depends(_))));
}

#[test]
fn what_upstream_says_is_in_the_table() {
    let o = get("fil_type").opcode;
    assert_eq!((o.dialect, o.value.default), (Dialect::SfzV1, Some(Preset::Word("lpf_2p"))));
    let at = |name| o.value.options.iter().find(|c| c.name == name).map(|c| c.dialect);
    assert_eq!((at("lpf_2p"), at("bpf_1p")), (Some(None), Some(Some(Dialect::SfzV2))));
    assert_eq!(get("amp_velcurve_64").opcode.index, Some((0, 127)));
    assert_eq!(get("volume").opcode.value.unit, Some("dB"));
    // Nothing's documented of what it takes, which isn't the same as text.
    assert_eq!(get("eg1_points").opcode.value.kind, None);
    // With no version of its own, it's of its opcode's.
    assert_eq!(get("amplitude_oncc1").opcode.dialect, Dialect::Aria);
    let names: Vec<_> = HEADERS.iter().map(|h| h.name).collect();
    assert_eq!(
        names,
        ["region", "group", "control", "global", "curve", "effect", "master", "midi", "sample"]
    );
    assert!(header("midi").unwrap().deprecated);
    assert_eq!((header("master").unwrap().dialect, header("regoin")), (Dialect::Aria, None));
}

/// Why a value isn't what the table says it takes. Only to try the table on real files: what's worth
/// saying of a value, and how loudly, is sfztidy's.
fn misfit(o: &Opcode, said: &str) -> Option<&'static str> {
    let v = o.value;
    if v.also.contains(&said) || v.options.iter().any(|c| c.name == said) {
        return None;
    }
    if !v.options.is_empty() {
        return Some("not one of its options");
    }
    let n = match v.kind {
        None | Some(Type::Text) => return None,
        Some(Type::Key) if crate::read::key(said).is_some() => return None,
        Some(Type::Float) => said.parse().ok(),
        Some(Type::Integer | Type::Key) => said.parse::<i64>().ok().map(|n| n as f64),
    };
    let Some(n) = n else { return Some("not its type") };
    let over = |b, past: fn(f64, f64) -> bool| matches!(b, Some(Bound::Number(b)) if past(n, b));
    (over(v.min, |n, b| n < b) || over(v.max, |n, b| n > b)).then_some("out of its range")
}

#[test]
fn values_are_judged_as_the_table_has_them() {
    for (text, want) in [
        ("key=c#4", None),
        ("key=-1", None),
        ("key=-2", Some("out of its range")),
        ("key=h4", Some("not its type")),
        ("key=60.5", Some("not its type")),
        ("pitch_keycenter=sample", None),
        ("lovel=0", None),
        ("end=-1", None),
        ("tune=0.23", None),
        ("tune=-108", None),
        ("amplitude_oncc80=200", None),
        ("set_cc72=63.5", None),
        ("cutoff=24000", None),
        ("trigger=atack", Some("not one of its options")),
        ("volume=9", None),
        ("volume=25", Some("out of its range")),
    ] {
        let (name, value) = text.split_once('=').unwrap();
        assert_eq!(misfit(get(name).opcode, value), want, "{text}");
    }
}

/// Every opcode `instrument` reads is documented, and starts from the same place, but where the
/// reader says otherwise.
#[test]
fn it_agrees_with_the_reader() {
    let r = crate::Region::default();
    for (name, is) in [
        ("lokey", f64::from(r.lokey)),
        ("hikey", f64::from(r.hikey)),
        ("pitch_keycenter", f64::from(r.pitch_keycenter)),
        ("pitch_keytrack", f64::from(r.pitch_keytrack)),
        ("tune", f64::from(r.tune)),
        ("transpose", f64::from(r.transpose)),
        ("volume", r.volume),
        ("pan", r.pan),
        ("amp_veltrack", r.amp_veltrack),
        ("lovel", f64::from(r.lovel)),
        ("hivel", f64::from(r.hivel)),
        ("seq_length", f64::from(r.seq_length)),
        ("seq_position", f64::from(r.seq_position)),
        ("lorand", r.lorand),
        ("hirand", r.hirand),
        ("group", r.group as f64),
        ("off_time", r.off_time),
        ("offset", r.offset as f64),
        ("ampeg_attack", r.ampeg_attack),
        ("ampeg_hold", r.ampeg_hold),
        ("ampeg_decay", r.ampeg_decay),
        ("ampeg_sustain", r.ampeg_sustain),
        ("ampeg_release", r.ampeg_release),
        ("output", f64::from(r.output)),
    ] {
        assert_eq!(get(name).opcode.value.default, Some(Preset::Number(is)), "{name}");
    }
    for name in ["sample", "key", "off_by", "off_mode", "end", "loop_mode", "loop_start", "loop_end"] {
        assert_eq!(get(name).opcode.of, None, "{name}");
    }
    assert_eq!(get("trigger").opcode.value.default, Some(Preset::Word("attack")));
    assert_eq!(get("default_path").opcode.value.kind, Some(Type::Text));
}

/// The corpus (`syntax`'s test says what it is) against the table: what it doesn't know, and what's
/// written that it wouldn't take, listed to be looked at. Neither is a failure: the files may be wrong.
#[test]
fn the_corpus_against_the_table() {
    let Some(folder) = std::env::var_os("SFZTIDY_CORPUS") else {
        eprintln!("skipped: set SFZTIDY_CORPUS to a folder of SFZ files to run it");
        return;
    };
    let (mut opcodes, mut variables) = (0, 0);
    let mut found = std::collections::BTreeMap::<String, usize>::new();
    let mut folders = vec![std::path::PathBuf::from(folder)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz")) {
                continue;
            }
            let t = Tree::new(std::fs::read(&path).unwrap());
            for n in t.nodes() {
                let what = match n.kind {
                    Kind::Header { name } => {
                        let name = t.text(name);
                        header(&name).is_none().then(|| format!("<{name}> isn't known"))
                    }
                    Kind::Opcode { name, value } => {
                        opcodes += 1;
                        let (name, value) = (t.text(name), t.text(value));
                        // Whatever it stands for isn't known till it's resolved (step 3).
                        if name.contains('$') || value.contains('$') {
                            variables += 1;
                            None
                        } else if let Some(f) = find(&name) {
                            misfit(f.opcode, &value).map(|why| format!("{}={value}: {why}", f.opcode.name))
                        } else {
                            Some(format!("{name} isn't known"))
                        }
                    }
                    _ => None,
                };
                if let Some(what) = what {
                    *found.entry(what).or_default() += 1;
                }
            }
        }
    }
    eprintln!("{opcodes} opcodes, {variables} with a $ passed over");
    for (what, times) in &found {
        eprintln!("{times:6} {what}");
    }
    assert!(opcodes > 0);
}
