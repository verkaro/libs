use super::*;

#[test]
fn links_names() {
    let l = links(
        "cap",
        &["system:capture_1".to_string()],
        &["system:capture_2".to_string(), "x:out".to_string()],
    );
    assert_eq!(l.len(), 3);
    assert!(l.contains(&("system:capture_1".to_string(), "cap:in_L".to_string())));
    assert!(l.contains(&("system:capture_2".to_string(), "cap:in_R".to_string())));
    assert!(l.contains(&("x:out".to_string(), "cap:in_R".to_string())));
}

#[test]
fn away_before_jack() {
    // No server named so: the capture waits, and says Away.
    let mut c = Capture::jack("captest-none", BTreeSet::new(), 0.1);
    let (mut l, mut r) = (vec![], vec![]);
    assert_eq!(c.read(&mut l, &mut r, 100), Chunk::Away);
    c.stop();
}

#[test]
fn links_for_any_number() {
    let ins = ["mic_1", "mic_2", "mic_3"];
    let l = links_for("rec", &ins, &[&["system:capture_1"], &[], &["system:capture_3", "x:out"]]);
    let want: BTreeSet<(String, String)> =
        [("system:capture_1", "rec:mic_1"), ("system:capture_3", "rec:mic_3"), ("x:out", "rec:mic_3")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
    assert_eq!(l, want);
    // The stereo call is the same as naming IN.
    let left = ["a:1".to_string()];
    let right = ["a:2".to_string()];
    assert_eq!(links("cap", &left, &right), links_for("cap", &IN, &[&left, &right]));
}

#[test]
fn inputs_refused() {
    let none: [&str; 0] = [];
    for (ins, says) in [
        (&none[..], "no inputs"),
        (&["a", ""][..], "no name"),
        (&["a", "b:c"][..], "':'"),
        (&["in_1", "in_2", "in_1"][..], "\"in_1\" is named twice"),
    ] {
        let e = Capture::inputs("captest-none", ins, BTreeSet::new(), 0.1).err().expect("refused");
        assert!(e.contains(says), "{ins:?}: {e}");
    }
    assert!(check_inputs(&IN).is_ok());
}

#[test]
fn away_before_jack_eight() {
    let ins: Vec<String> = (1..=8).map(|i| format!("in_{i}")).collect();
    let mut c = Capture::inputs("captest-none", &ins, BTreeSet::new(), 0.1).unwrap();
    assert_eq!(c.input_names(), &ins[..]);
    let mut chans = vec![Vec::new(); 8];
    assert_eq!(c.read_into(&mut chans, 100), Chunk::Away);
    assert!(chans.iter().all(Vec::is_empty));
    c.stop();
}

#[test]
#[should_panic(expected = "read is for two inputs")]
fn read_wants_two() {
    let c = Capture::inputs("captest-none", &["a", "b", "c"], BTreeSet::new(), 0.1);
    let (mut l, mut r) = (vec![], vec![]);
    c.unwrap().read(&mut l, &mut r, 10);
}
