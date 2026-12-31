//! What a layout would write to a Focusrite as it is now, printed and not written: a dry run of
//! `Layout::apply`. Reads the card only.
//!
//! ```sh
//! cargo run -p hw-focusrite --example layout -- /dev/snd/by-id/usb-Focusrite_Clarett+_8Pre_SERIAL-00 internal
//! ```
//!
//! `talkback` and `marker` after it, either or both, are `Layout::with_talkback` and `with_marker`.

use hw_focusrite::layout::{Layout, Rig, Way};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (Some(path), Some(way)) = (args.next(), args.next()) else {
        return Err("layout CONTROL-DEVICE internal|external [talkback] [marker]".into());
    };
    let way = Way::named(&way).ok_or("internal or external")?;
    let extras: Vec<String> = args.collect();
    if let Some(x) = extras.iter().find(|x| !matches!(x.as_str(), "talkback" | "marker")) {
        return Err(format!("{x}? talkback or marker"));
    }
    let mut card =
        hw_focusrite::Card::open(std::path::Path::new(&path)).map_err(|e| format!("{path}: {e}"))?;
    let (name, _) = card.name().map_err(|e| e.to_string())?;
    let rig =
        Rig::named(&name).ok_or(format!("{name}: not a rig laid out (the 18i20 or the Clarett+ 8Pre)"))?;
    let f = hw_focusrite::Focusrite::read(&mut card).map_err(|e| e.to_string())?.ok_or("not a Focusrite")?;
    let now = hw_focusrite::routes(&mut card, &f).map_err(|e| e.to_string())?;
    let mixing = hw_focusrite::Mixing::read(&mut card, &f).map_err(|e| e.to_string())?;
    let mut layout = Layout::of(rig, way);
    for x in &extras {
        layout = if x == "marker" { layout.with_marker() } else { layout.with_talkback() };
    }
    let writes = layout.writes(&f, &now, &mixing).map_err(|e| e.to_string())?;
    println!(
        "{} laid out {}{}{}: {} controls would change (nothing written)",
        rig.name(),
        way.word(),
        if layout.talkback.is_some() { ", with a talkback" } else { "" },
        if layout.marker.is_some() { ", with a marker" } else { "" },
        writes.len()
    );
    for w in writes {
        println!("  {}", w.what);
    }
    Ok(())
}
