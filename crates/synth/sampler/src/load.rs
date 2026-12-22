//! Instruments in memory: an SFZ's regions, each with its sample.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_sfz::resolve::Folder;
use file_sfz::{LoopMode, Region, Unknown};

/// A sample in memory, a `Vec` a channel.
pub struct Sample {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
}

/// A region and its sample.
pub struct Zone {
    pub region: Region,
    pub sample: Arc<Sample>,
}

/// An SFZ file, ready to play.
pub struct Instrument {
    zones: Vec<Zone>,
    /// What the reader left out, and its line.
    pub passed: Vec<(usize, String)>,
}

/// Why `region` can't be played here.
fn playable(region: &Region, sample: &Sample) -> Result<(), String> {
    let at = |what: &str| Err(format!("line {}: {what}", region.line));
    if matches!(region.loop_mode, LoopMode::Continuous | LoopMode::Sustain) {
        return at("loops aren't played yet");
    }
    match sample.channels.len() {
        1 | 2 => Ok(()),
        n => at(&format!("its sample has {n} channels")),
    }
}

impl Instrument {
    /// From regions and samples already in hand.
    pub fn new(zones: Vec<Zone>) -> Result<Instrument, String> {
        for z in &zones {
            playable(&z.region, &z.sample)?;
        }
        Ok(Instrument { zones, passed: Vec::new() })
    }

    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Whether any sample is stereo.
    pub fn stereo(&self) -> bool {
        self.zones.iter().any(|z| z.sample.channels.len() == 2)
    }

    pub fn covers(&self, key: u8) -> bool {
        self.zones.iter().any(|z| (z.region.lokey..=z.region.hikey).contains(&key))
    }

    /// The key to strike when the host has `key` in mind: its own if every region takes any key
    /// (the first's centre), else `key` if a region takes it, else the first region's lowest.
    pub fn key_near(&self, key: u8) -> u8 {
        match self.zones.first() {
            Some(z) if self.zones.iter().all(|z| (z.region.lokey, z.region.hikey) == (0, 127)) => {
                z.region.pitch_keycenter
            }
            Some(z) if !self.covers(key) => z.region.lokey,
            _ => key,
        }
    }
}

/// Reads instruments, each sample once however many name it. Off JACK's thread.
#[derive(Default)]
pub struct Loader {
    samples: HashMap<PathBuf, Arc<Sample>>,
}

fn read(path: &Path) -> Result<Sample, String> {
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let flac = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("flac"));
    let (rate, channels) = if flac {
        let f = file_flac::read_f64(path).map_err(|e| said(&e))?;
        (f.rate, f.channels)
    } else {
        let mut r = file_wav::Reader::open_any(path).map_err(|e| said(&e))?;
        (r.rate(), r.read_channels_f64().map_err(|e| said(&e))?)
    };
    let channels = channels.into_iter().map(|c| c.into_iter().map(|v| v as f32).collect()).collect();
    Ok(Sample { rate, channels })
}

impl Loader {
    pub fn sample(&mut self, path: &Path) -> Result<Arc<Sample>, String> {
        if let Some(s) = self.samples.get(path) {
            return Ok(s.clone());
        }
        let s = Arc::new(read(path)?);
        self.samples.insert(path.into(), s.clone());
        Ok(s)
    }

    /// An SFZ file, with what it includes, and its samples, whose paths are from its folder.
    pub fn load(&mut self, path: &Path, unknown: Unknown) -> Result<Instrument, String> {
        let said = |e: String| format!("{}: {e}", path.display());
        let folder = path.parent().unwrap_or(Path::new("."));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let read = file_sfz::instrument_in(&name, &Folder(folder.into()), unknown)
            .map_err(|e| said(e.to_string()))?;
        if read.regions.is_empty() {
            return Err(said("no regions".into()));
        }
        let mut zones = Vec::new();
        for region in read.regions {
            let sample = self.sample(&folder.join(&region.sample))?;
            playable(&region, &sample).map_err(said)?;
            zones.push(Zone { region, sample });
        }
        Ok(Instrument { zones, passed: read.passed })
    }
}
