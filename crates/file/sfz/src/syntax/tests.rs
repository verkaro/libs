use super::*;
use crate::parse;

/// The tree, once it's been seen to hold together.
fn tree(source: impl Into<Vec<u8>>) -> Tree {
    let source = source.into();
    let t = Tree::new(source.clone());
    whole(&t, &source);
    t
}

/// What's so of every tree, whatever it was read from.
fn whole(t: &Tree, source: &[u8]) {
    let shown = || String::from_utf8_lossy(source).into_owned();
    assert_eq!(t.print(), source, "{:?}", shown());
    let mut at = 0;
    for n in t.nodes() {
        assert_eq!(n.span.start, at, "end to end: {:?}", shown());
        assert!(!n.span.is_empty(), "none empty: {:?}", shown());
        at = n.span.end;
        let within = |s: Span| assert!(n.span.start <= s.start && s.start <= s.end && s.end <= n.span.end);
        let trimmed = |s: Span| {
            let b = t.bytes(s);
            assert!(!b.first().is_some_and(|&b| space(b)) && !b.last().is_some_and(|&b| space(b)));
        };
        match n.kind {
            Kind::Header { name } => within(name),
            Kind::Include { path } => within(path),
            Kind::Define { name, value } => {
                within(name);
                within(value);
                assert!(!name.is_empty());
            }
            Kind::Opcode { name, value } => {
                within(name);
                within(value);
                trimmed(value);
                assert!(!name.is_empty());
                if t.bytes(name) != b"base64data" {
                    assert!(!t.bytes(value).iter().any(|&b| line_end(b) || b == b'<'), "{:?}", shown());
                }
            }
            _ => {}
        }
        if !matches!(n.kind, Kind::Space) {
            trimmed(Span { start: n.span.start, end: n.span.start + 1 });
        }
    }
    assert_eq!(at, source.len());
    // Each node is under one header, or is one.
    let blocks = t.blocks();
    let held: usize = blocks.iter().map(|b| b.under.len() + usize::from(b.header.is_some())).sum();
    assert_eq!(held, t.nodes().len());
}

/// Each node but the space between, written short.
fn said(source: &str) -> Vec<String> {
    let t = tree(source);
    let s = |s: Span| t.text(s).into_owned();
    t.nodes()
        .iter()
        .filter_map(|n| {
            Some(match n.kind {
                Kind::Space | Kind::Newline => return None,
                Kind::Bom => "bom".into(),
                Kind::LineComment | Kind::BlockComment => format!("comment {}", s(n.span)),
                Kind::Header { name } => format!("<{}>", s(name)),
                Kind::Opcode { name, value } => format!("{}={}", s(name), s(value)),
                Kind::Define { name, value } => format!("define {}={}", s(name), s(value)),
                Kind::Include { path } => format!("include {}", s(path)),
                Kind::Variable => format!("variable {}", s(n.span)),
                Kind::Error(p) => format!("{p:?} {}", s(n.span)),
            })
        })
        .collect()
}

#[test]
fn an_instrument_is_cut_into_its_pieces() {
    let text = "\u{feff}// A kit\r\n<control> default_path=samples/\r\n#define $KEY 36\r\n\
                #include \"maps\\low.sfz\"\r\n\n/* two\nlines */ <region>sample=a b.wav key=$KEY // said\n";
    let want = [
        "bom",
        "comment // A kit",
        "<control>",
        "default_path=samples/",
        "define KEY=36",
        "include maps\\low.sfz",
        "comment /* two\nlines */",
        "<region>",
        "sample=a b.wav",
        "key=$KEY",
        "comment // said",
    ];
    assert_eq!(said(text), want);
}

#[test]
fn any_value_may_hold_spaces_and_none_passes_its_line() {
    for (text, want) in [
        // The misreading that stops today's reader.
        ("label_cc27=Release vol", vec!["label_cc27=Release vol"]),
        ("a=one two b=3", vec!["a=one two", "b=3"]),
        ("a=one  \t two \t\nb=3", vec!["a=one  \t two", "b=3"]),
        ("a= 5", vec!["a=5"]),
        ("a=\nb=3", vec!["a=", "b=3"]),
        ("a= b=3", vec!["a=", "b=3"]),
        ("a=\t", vec!["a="]),
        ("a=x<group>b=3", vec!["a=x", "<group>", "b=3"]),
        ("a=x b <group>", vec!["a=x b", "<group>"]),
        // Not a name before the =, so not an opcode.
        ("a=x -=y", vec!["a=x -=y"]),
        ("a=x=y", vec!["a=x=y"]),
        ("a=x\rb=y", vec!["a=x", "b=y"]),
    ] {
        assert_eq!(said(text), want, "{text:?}");
    }
}

#[test]
fn a_comment_ends_a_value_and_a_lone_slash_does_not() {
    for (text, want) in [
        // sfzlint takes the next line into this one.
        ("default_path=samples/\n<region>", vec!["default_path=samples/", "<region>"]),
        ("default_path=samples/ // here", vec!["default_path=samples/", "comment // here"]),
        ("sample=a/b//c d=1\ne=2", vec!["sample=a/b", "comment //c d=1", "e=2"]),
        ("sample=a/*b*/c=1", vec!["sample=a", "comment /*b*/", "c=1"]),
        ("a=1 /* b=2\nc=3 */ d=4", vec!["a=1", "comment /* b=2\nc=3 */", "d=4"]),
        ("/*/ a=1 */b=2", vec!["comment /*/ a=1 */", "b=2"]),
        ("/**/b=2", vec!["comment /**/", "b=2"]),
        ("// a /* b\nc=1", vec!["comment // a /* b", "c=1"]),
        ("/", vec!["NotOpcode /"]),
    ] {
        assert_eq!(said(text), want, "{text:?}");
    }
}

#[test]
fn a_directive_ends_a_value_and_another_hash_does_not() {
    for (text, want) in [
        ("key=c#4 a=1", vec!["key=c#4", "a=1"]),
        ("a=x #4 b=1", vec!["a=x #4", "b=1"]),
        ("a=x #defined b=1", vec!["a=x #defined", "b=1"]),
        ("a=x #define $B 1 c=2", vec!["a=x", "define B=1", "c=2"]),
        ("a=x #include \"b c.sfz\" d=2", vec!["a=x", "include b c.sfz", "d=2"]),
        ("a=x#include \"b\"", vec!["a=x#include \"b\""]),
        // Its name and its value are one word each, whatever is in them.
        ("#define $A 1 #define $B 2", vec!["define A=1", "define B=2"]),
        ("#define$A <region>", vec!["define A=<region>"]),
        ("#define $A-b $C$D// e", vec!["define A-b=$C$D", "comment // e"]),
        ("#define $A  \nb=1", vec!["define A=", "b=1"]),
        ("#include\t\"\"", vec!["include "]),
    ] {
        assert_eq!(said(text), want, "{text:?}");
    }
}

#[test]
fn a_variable_may_be_anywhere() {
    for (text, want) in [
        ("amp_velcurve_$N=1", vec!["amp_velcurve_$N=1"]),
        ("a=1 on_lo$CC=2", vec!["a=1", "on_lo$CC=2"]),
        ("<$H>", vec!["<$H>"]),
        ("$ALL\nkey=1", vec!["variable $ALL", "key=1"]),
        ("amp$REST key=1", vec!["variable amp$REST", "key=1"]),
        ("$A-b<region>", vec!["variable $A-b", "<region>"]),
        // Whoever expands it cuts the value again.
        ("a=60 $MORE", vec!["a=60 $MORE"]),
    ] {
        assert_eq!(said(text), want, "{text:?}");
    }
}

#[test]
fn base64_runs_on_to_the_next_header() {
    let text = "<sample> name=a.wav base64data=T2dn//8A\r\nUwAC=\n AAAA==\n\n<region> sample=a.wav";
    let want =
        ["<sample>", "name=a.wav", "base64data=T2dn//8A\r\nUwAC=\n AAAA==", "<region>", "sample=a.wav"];
    assert_eq!(said(text), want);
}

#[test]
fn one_fault_is_one_error_and_reading_goes_on() {
    for (text, want) in [
        ("<region sample=a key=1\nkey=2", vec!["HeaderNotClosed <region sample=a key=1", "key=2"]),
        ("<region <group> a=1", vec!["HeaderNotClosed <region", "<group>", "a=1"]),
        ("<re gion> a=1", vec!["HeaderName <re gion>", "a=1"]),
        ("<>", vec!["HeaderName <>"]),
        ("<", vec!["HeaderNotClosed <"]),
        (
            "a=1 <region> rubbish b=2 // c\nd=3",
            vec!["a=1", "<region>", "NoEquals rubbish b=2", "comment // c", "d=3"],
        ),
        ("key = 60 <region>", vec!["NoEquals key = 60", "<region>"]),
        ("bad #define $A 1", vec!["NoEquals bad", "define A=1"]),
        ("=5\na=1", vec!["NotOpcode =5", "a=1"]),
        ("> a=1", vec!["NotOpcode > a=1"]),
        ("é=5", vec!["NotOpcode é=5"]),
        ("#defin $A 1\na=1", vec!["Directive #defin $A 1", "a=1"]),
        ("# a note\na=1", vec!["Directive # a note", "a=1"]),
        ("#define A 1\na=1", vec!["DefineName #define A 1", "a=1"]),
        ("#define   \na=1", vec!["DefineName #define", "a=1"]),
        ("#define $ 1\na=1", vec!["DefineName #define $ 1", "a=1"]),
        ("#include <a.sfz>\na=1", vec!["IncludePath #include <a.sfz>", "a=1"]),
        ("#include \"a.sfz\n<region>", vec!["IncludePath #include \"a.sfz", "<region>"]),
        ("#include a.sfz <region>", vec!["IncludePath #include a.sfz", "<region>"]),
        ("a=1\n/* b=2\n<region>", vec!["a=1", "CommentNotClosed /* b=2\n<region>"]),
    ] {
        assert_eq!(said(text), want, "{text:?}");
    }
}

#[test]
fn blocks_are_a_header_and_what_is_under_it() {
    // The broken header keeps its own, so b=2 is never put on the region above.
    let t = tree("z=0\n<region> a=1\n<regi on> b=2\n<region>");
    let names = |b: &Block| -> Vec<String> {
        let under = &t.nodes()[b.under.clone()];
        under
            .iter()
            .filter_map(|n| match n.kind {
                Kind::Opcode { name, .. } => Some(t.text(name).into_owned()),
                _ => None,
            })
            .collect()
    };
    let blocks = t.blocks();
    let heads: Vec<_> = blocks.iter().map(|b| b.header.map(|h| t.text(t.nodes()[h].span))).collect();
    let heads: Vec<_> = heads.iter().map(|h| h.as_deref()).collect();
    assert_eq!(heads, [None, Some("<region>"), Some("<regi on>"), Some("<region>")]);
    assert_eq!(blocks.iter().map(names).collect::<Vec<_>>(), [vec!["z"], vec!["a"], vec!["b"], vec![]]);
    assert_eq!(t.problems().count(), 1);
    assert_eq!(tree("").blocks(), [Block { header: None, under: 0..0 }]);
}

#[test]
fn a_place_is_a_line_and_a_column_in_characters() {
    let t = tree("a=é b=1\r\n/* x\ny */ c=2\rd=3");
    let mut places = Vec::new();
    for n in t.nodes() {
        if let Kind::Opcode { name, .. } = n.kind {
            let p = t.place(name.start);
            places.push((p.line, p.column));
        }
    }
    assert_eq!(places, [(1, 1), (1, 5), (3, 6), (4, 1)]);
    assert_eq!(t.place(usize::MAX), Place { line: 4, column: 4 });
    assert_eq!(tree("").place(0), Place { line: 1, column: 1 });
}

#[test]
fn bytes_that_are_not_utf8_are_kept() {
    let t = tree(b"<region> sample=caf\xe9.wav key=60".to_vec());
    let Kind::Opcode { value, .. } = t.nodes()[2].kind else { panic!("{:?}", t.nodes()) };
    assert_eq!(t.bytes(value), b"caf\xe9.wav");
    assert_eq!(t.text(value), "caf\u{fffd}.wav");
}

/// What `parse` takes, the tree cuts the same way.
fn as_parse_has_it(text: &str) -> bool {
    let Ok(sfz) = parse(text) else { return false };
    let t = tree(text);
    let mut got: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for n in t.nodes() {
        match n.kind {
            Kind::Header { name } => got.push((t.text(name).into(), Vec::new())),
            Kind::Opcode { name, value } => {
                got.last_mut().unwrap().1.push((t.text(name).into(), t.text(value).into()))
            }
            _ => {}
        }
    }
    let want: Vec<_> = sfz.sections.into_iter().map(|s| (s.header, s.opcodes)).collect();
    assert_eq!(got, want);
    assert_eq!(t.problems().count(), 0);
    true
}

#[test]
fn it_agrees_with_parse() {
    for text in [
        "// a bank\n<control> default_path=samples/\n<global> volume=6.4\n\
         <region> sample=02 Piano/060 C4.wav lokey=60 loop_mode=no_loop\n<empty>\n",
        "/* one\n two */ <region>sample=a b.wav key=36 <region> sample=c\\d.wav // said\n",
    ] {
        assert!(as_parse_has_it(text), "{text}");
    }
}

/// Bytes, and pieces of SFZ in no order, neither of which may stop it.
#[test]
fn nothing_stops_it() {
    const PIECES: [&[u8]; 32] = [
        b"<",
        b">",
        b"<region>",
        b"<group",
        b"=",
        b"key=60",
        b"sample=a b",
        b"base64data=",
        b"#",
        b"#define ",
        b"#include ",
        b"\"",
        b"$",
        b"$KEY",
        b"/",
        b"//",
        b"/*",
        b"*/",
        b" ",
        b"\t",
        b"\n",
        b"\r",
        b"\r\n",
        b"_",
        b"4",
        b"\xEF\xBB\xBF",
        b"\xC3\xA9",
        b"\xFF",
        b"\0",
        b"define",
        b"-",
        b"\\",
    ];
    let runs = if std::env::var_os("FAMILY_SLOW").is_some() { 2_000_000 } else { 50_000 };
    for seed in 0..runs {
        let below = |k: u64, n: usize| (core_rng::draw(seed, k, 0, 0) * n as f64) as usize;
        let mut text = Vec::new();
        for k in 1..1 + below(0, 24) as u64 {
            match seed % 4 {
                0 => text.push(below(k, 256) as u8),
                _ => text.extend(PIECES[below(k, PIECES.len())]),
            }
        }
        tree(text);
    }
}

/// Every SFZ in the folder `SFZTIDY_CORPUS` names, published instruments fetched by sfztidy's
/// script and kept out of git: each comes back whole. Faults are listed, since one may be the file's.
#[test]
fn the_corpus_comes_back_whole() {
    let Some(folder) = std::env::var_os("SFZTIDY_CORPUS") else {
        eprintln!("skipped: set SFZTIDY_CORPUS to a folder of SFZ files to run it");
        return;
    };
    let (mut files, mut agreed, mut faults) = (0, 0, Vec::new());
    let mut folders = vec![std::path::PathBuf::from(folder)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz")) {
                let source = std::fs::read(&path).unwrap();
                let t = tree(source.clone());
                files += 1;
                agreed += usize::from(std::str::from_utf8(&source).is_ok_and(as_parse_has_it));
                for (span, p) in t.problems() {
                    faults.push(format!("{}:{}: {p}", path.display(), t.place(span.start).line));
                }
            }
        }
    }
    eprintln!("{files} files, {agreed} of them read by parse too");
    eprintln!("{} faults\n{}", faults.len(), faults.join("\n"));
    assert!(files > 0);
}
