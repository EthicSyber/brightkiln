//! The soundboard: named pads that play sounds through a [`Mixer`], and layouts you can save and load.
//!
//! A [`Soundboard`] is a list of **pads**. Each pad has a sound and settings (volume, pan, pitch in semitones, the bus it
//! plays into, a key that triggers it) and says how it behaves:
//!
//! - **Mode.** [`PadMode::OneShot`] plays the sound when pressed and lets it finish. [`PadMode::Loop`] starts the sound
//!   looping when pressed and stops it when pressed again. [`PadMode::Hold`] loops the sound while the pad is held and
//!   stops it when it is released.
//! - **Polyphony.** How many copies of the pad's sound can play at once. Pressing again beyond that fades out the oldest.
//! - **Choke group.** Pads in the same group silence each other, the pad itself included: pressing one fades out whatever
//!   the others (and it) were playing. A closed hi-hat cutting off an open one is the classic case.
//! - **Fade out.** How long (in milliseconds) a pad's voices take to fade when something stops them.
//!
//! A [`Layout`] is the whole setup (pads, buses, master volume) as plain data. It is saved as a JSON text file, which is
//! readable and editable by hand, and loaded back with [`Soundboard::load`]. Sounds are *not* stored in the layout: a pad
//! names a file, relative to the layout file, and loading reads it.
//!
//! The soundboard does not own the mixer: every call that needs it takes it as an argument, so one mixer can serve a
//! soundboard and anything else that plays sound.
//!
//! ```
//! use brightkiln::audio::mixer::Mixer;
//! use brightkiln::audio::soundboard::{PadSpec, Soundboard};
//! use brightkiln::audio::synth::{tone, Waveform};
//! use brightkiln::keys::BK_K_SPACE;
//!
//! let mut mixer = Mixer::new(48_000, 2).unwrap();
//! let mut board = Soundboard::new("effects");
//! let mut spec = PadSpec::new("blip");
//! spec.key = Some(BK_K_SPACE as u32);
//! let blip = tone(Waveform::Square, 880.0, 0.1, 48_000, 0.3).unwrap();
//! let pad = board.add_pad(&mut mixer, spec, Some(&blip)).unwrap();
//! assert_eq!(board.press_key(&mut mixer, BK_K_SPACE as u32), (vec![pad], None));
//! assert_eq!(mixer.voice_count(), 1);
//! ```

use super::buffer::AudioBuffer;
use super::decode::decode_file;
use super::json::{self, Json};
use super::mixer::{BusId, Loop, Mixer, PlayOptions, PreparedSound, SoundId, VoiceId};
use super::mixer::{BK_MIXER_MAX_BUSES, BK_MIXER_MAX_TOTAL_SAMPLES, BK_MIXER_MAX_VOLUME};
use super::AudioError;
use std::path::{Component, Path, PathBuf};

/// The most pads in a soundboard.
pub const BK_SOUNDBOARD_MAX_PADS: usize = 256;
/// The most copies of a pad's sound that can play at once.
pub const BK_SOUNDBOARD_MAX_POLYPHONY: u32 = 32;
/// The text that marks a layout file.
pub const BK_SOUNDBOARD_FORMAT: &str = "brightkiln-soundboard";
/// The layout file version this code writes (and the newest it reads).
pub const BK_SOUNDBOARD_VERSION: u32 = 1;

/// How a pad behaves when pressed and released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadMode {
    /// Plays the sound once; a release does nothing.
    OneShot,
    /// A press starts the sound looping; the next press stops it.
    Loop,
    /// Loops the sound while held; the release stops it.
    Hold,
}

impl PadMode {
    fn name(self) -> &'static str {
        match self {
            PadMode::OneShot => "one-shot",
            PadMode::Loop => "loop",
            PadMode::Hold => "hold",
        }
    }

    fn from_name(s: &str) -> Option<PadMode> {
        match s {
            "one-shot" => Some(PadMode::OneShot),
            "loop" => Some(PadMode::Loop),
            "hold" => Some(PadMode::Hold),
            _ => None,
        }
    }
}

/// The settings of one pad.
#[derive(Clone, Debug, PartialEq)]
pub struct PadSpec {
    /// A name (1 to 64 bytes).
    pub name: String,
    /// The sound file, relative to the layout file, with forward slashes. Empty for a pad with no sound yet.
    pub file: String,
    /// A key that triggers the pad: whatever number your program uses for keys (the `K_` constants will do).
    pub key: Option<u32>,
    /// How a press plays it.
    pub mode: PadMode,
    /// Linear volume, 0.0 to 16.0.
    pub volume: f32,
    /// -1.0 (left) to 1.0 (right).
    pub pan: f32,
    /// Pitch in semitones, -48 to 48 (12 is an octave up).
    pub pitch_semitones: f32,
    /// How many copies can play at once, 1 to 32.
    pub polyphony: u32,
    /// Pads in the same choke group stop each other: starting one stops the others.
    pub choke_group: Option<u8>,
    /// The bus the pad plays into: "master" or the name of a bus in the layout.
    pub bus: String,
    /// How long the pad's voices take to fade out when stopped, 0 to 10000 ms.
    pub fade_out_ms: f32,
}

impl PadSpec {
    /// A pad with this name and the usual settings: one-shot, full volume, centred, no pitch change, four copies at once,
    /// into the master, a 10 ms fade-out.
    pub fn new(name: &str) -> PadSpec {
        PadSpec {
            name: name.to_string(),
            file: String::new(),
            key: None,
            mode: PadMode::OneShot,
            volume: 1.0,
            pan: 0.0,
            pitch_semitones: 0.0,
            polyphony: 4,
            choke_group: None,
            bus: "master".to_string(),
            fade_out_ms: 10.0,
        }
    }

    fn validate(&self) -> Result<(), String> {
        let in_range = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if self.name.is_empty() || self.name.len() > 64 {
            return Err("a pad name is 1 to 64 bytes".to_string());
        }
        if self.file.len() > 1024 {
            return Err("a file path is at most 1024 bytes".to_string());
        }
        if self.bus.is_empty() || self.bus.len() > 64 {
            return Err("a bus name is 1 to 64 bytes".to_string());
        }
        if !in_range(self.volume, 0.0, BK_MIXER_MAX_VOLUME) {
            return Err(format!("the volume must be from 0 to {BK_MIXER_MAX_VOLUME}, not {}", self.volume));
        }
        if !in_range(self.pan, -1.0, 1.0) {
            return Err(format!("the pan must be from -1 to 1, not {}", self.pan));
        }
        if !in_range(self.pitch_semitones, -48.0, 48.0) {
            return Err(format!("the pitch must be from -48 to 48 semitones, not {}", self.pitch_semitones));
        }
        if self.polyphony == 0 || self.polyphony > BK_SOUNDBOARD_MAX_POLYPHONY {
            return Err(format!(
                "the polyphony must be from 1 to {BK_SOUNDBOARD_MAX_POLYPHONY}, not {}",
                self.polyphony
            ));
        }
        if !in_range(self.fade_out_ms, 0.0, 10_000.0) {
            return Err(format!("the fade-out must be from 0 to 10000 ms, not {}", self.fade_out_ms));
        }
        Ok(())
    }
}

/// A bus in a layout.
#[derive(Clone, Debug, PartialEq)]
pub struct BusSpec {
    /// The bus's name.
    pub name: String,
    /// "master", or a bus listed earlier.
    pub parent: String,
    /// Linear volume.
    pub volume: f32,
    /// Muted or not.
    pub muted: bool,
}

/// A whole setup: buses and pads, as data that can be saved and loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The layout's name.
    pub name: String,
    /// The master bus's volume.
    pub master_volume: f32,
    /// The buses, parents before children.
    pub buses: Vec<BusSpec>,
    /// The pads.
    pub pads: Vec<PadSpec>,
}

impl Layout {
    /// An empty layout with this name.
    pub fn new(name: &str) -> Layout {
        Layout { name: name.to_string(), master_volume: 1.0, buses: Vec::new(), pads: Vec::new() }
    }

    /// Checks everything: ranges, names, that buses are listed after their parents, that pads name buses that exist.
    pub fn validate(&self) -> Result<(), AudioError> {
        if self.name.len() > 64 {
            return Err("a layout name is at most 64 bytes".into());
        }
        if !self.master_volume.is_finite() || !(0.0..=BK_MIXER_MAX_VOLUME).contains(&self.master_volume) {
            return Err(format!(
                "the master volume must be from 0 to {BK_MIXER_MAX_VOLUME}, not {}",
                self.master_volume
            )
            .into());
        }
        if self.pads.len() > BK_SOUNDBOARD_MAX_PADS {
            return Err(
                format!("a soundboard has at most {BK_SOUNDBOARD_MAX_PADS} pads, not {}", self.pads.len()).into()
            );
        }
        if self.buses.len() >= BK_MIXER_MAX_BUSES {
            return Err(format!("a layout has at most {} buses besides the master", BK_MIXER_MAX_BUSES - 1).into());
        }
        for (i, b) in self.buses.iter().enumerate() {
            let at = |why: &str| format!("bus {} (\"{}\"): {why}", i + 1, b.name);
            if b.name.is_empty() || b.name.len() > 64 {
                return Err(at("a bus name is 1 to 64 bytes").into());
            }
            if b.name == "master" {
                return Err(at("\"master\" is the name of the master bus, which is always there").into());
            }
            if self.buses[..i].iter().any(|o| o.name == b.name) {
                return Err(at("there is another bus with this name").into());
            }
            if b.parent != "master" && !self.buses[..i].iter().any(|o| o.name == b.parent) {
                return Err(
                    at(&format!("its parent \"{}\" must be \"master\" or a bus listed before it", b.parent)).into()
                );
            }
            if !b.volume.is_finite() || !(0.0..=BK_MIXER_MAX_VOLUME).contains(&b.volume) {
                return Err(at(&format!("the volume must be from 0 to {BK_MIXER_MAX_VOLUME}, not {}", b.volume)).into());
            }
        }
        for (i, p) in self.pads.iter().enumerate() {
            p.validate().map_err(|e| format!("pad {} (\"{}\"): {e}", i + 1, p.name))?;
            if p.bus != "master" && !self.buses.iter().any(|b| b.name == p.bus) {
                return Err(format!("pad {} (\"{}\"): there is no bus called \"{}\"", i + 1, p.name, p.bus).into());
            }
        }
        Ok(())
    }

    /// The layout as JSON text.
    pub fn to_json(&self) -> String {
        let uint = |n: u32| Json::Num(n as f64);
        let buses = self
            .buses
            .iter()
            .map(|b| {
                Json::Obj(vec![
                    ("name".into(), Json::Str(b.name.clone())),
                    ("parent".into(), Json::Str(b.parent.clone())),
                    ("volume".into(), Json::from_f32(b.volume)),
                    ("muted".into(), Json::Bool(b.muted)),
                ])
            })
            .collect();
        let pads = self
            .pads
            .iter()
            .map(|p| {
                Json::Obj(vec![
                    ("name".into(), Json::Str(p.name.clone())),
                    ("file".into(), Json::Str(p.file.clone())),
                    ("key".into(), p.key.map_or(Json::Null, uint)),
                    ("mode".into(), Json::Str(p.mode.name().to_string())),
                    ("volume".into(), Json::from_f32(p.volume)),
                    ("pan".into(), Json::from_f32(p.pan)),
                    ("pitch_semitones".into(), Json::from_f32(p.pitch_semitones)),
                    ("polyphony".into(), uint(p.polyphony)),
                    ("choke_group".into(), p.choke_group.map_or(Json::Null, |g| uint(g as u32))),
                    ("bus".into(), Json::Str(p.bus.clone())),
                    ("fade_out_ms".into(), Json::from_f32(p.fade_out_ms)),
                ])
            })
            .collect();
        json::write(&Json::Obj(vec![
            ("format".into(), Json::Str(BK_SOUNDBOARD_FORMAT.to_string())),
            ("version".into(), uint(BK_SOUNDBOARD_VERSION)),
            ("name".into(), Json::Str(self.name.clone())),
            ("master_volume".into(), Json::from_f32(self.master_volume)),
            ("buses".into(), Json::Arr(buses)),
            ("pads".into(), Json::Arr(pads)),
        ]))
    }

    /// Reads a layout from JSON text and validates it. Fields that are missing take their usual values; unknown fields
    /// are ignored (so a newer file with extras still loads); a file made by a newer version is refused.
    pub fn from_json(text: &str) -> Result<Layout, AudioError> {
        let root = json::parse(text)?;
        if !matches!(root, Json::Obj(_)) {
            return Err("this is not a soundboard layout: the top level must be an object".into());
        }
        if root.get("format") != Some(&Json::Str(BK_SOUNDBOARD_FORMAT.to_string())) {
            return Err(format!(
                "this is not a soundboard layout (it does not say \"format\": \"{BK_SOUNDBOARD_FORMAT}\")"
            )
            .into());
        }
        match root.get("version") {
            Some(Json::Num(v)) if *v == v.trunc() && *v >= 1.0 => {
                if *v > BK_SOUNDBOARD_VERSION as f64 {
                    return Err(format!("this layout was made by a newer version (file version {v}; this reads up to {BK_SOUNDBOARD_VERSION})").into());
                }
            }
            _ => return Err("the layout's \"version\" must be a whole number".into()),
        }
        let mut layout = Layout::new(&text_field(&root, "name", "")?);
        layout.master_volume = number_field(&root, "master_volume", 1.0)?;
        for (i, b) in list_field(&root, "buses")?.iter().enumerate() {
            let at = |e: String| format!("bus {}: {e}", i + 1);
            layout.buses.push(BusSpec {
                name: required_text(b, "name").map_err(at)?,
                parent: text_field(b, "parent", "master").map_err(at)?,
                volume: number_field(b, "volume", 1.0).map_err(at)?,
                muted: bool_field(b, "muted", false).map_err(at)?,
            });
        }
        for (i, p) in list_field(&root, "pads")?.iter().enumerate() {
            let at = |e: String| format!("pad {}: {e}", i + 1);
            let mode_name = text_field(p, "mode", "one-shot").map_err(at)?;
            let mut spec = PadSpec::new(&required_text(p, "name").map_err(at)?);
            spec.file = text_field(p, "file", "").map_err(at)?;
            spec.key = whole_field(p, "key", u32::MAX as f64).map_err(at)?.map(|n| n as u32);
            spec.mode = PadMode::from_name(&mode_name).ok_or_else(|| {
                at(format!("the mode must be \"one-shot\", \"loop\" or \"hold\", not \"{mode_name}\""))
            })?;
            spec.volume = number_field(p, "volume", 1.0).map_err(at)?;
            spec.pan = number_field(p, "pan", 0.0).map_err(at)?;
            spec.pitch_semitones = number_field(p, "pitch_semitones", 0.0).map_err(at)?;
            spec.polyphony = whole_field(p, "polyphony", 1e9).map_err(at)?.map_or(4, |n| n as u32);
            spec.choke_group = whole_field(p, "choke_group", 255.0).map_err(at)?.map(|n| n as u8);
            spec.bus = text_field(p, "bus", "master").map_err(at)?;
            spec.fade_out_ms = number_field(p, "fade_out_ms", 10.0).map_err(at)?;
            layout.pads.push(spec);
        }
        layout.validate()?;
        Ok(layout)
    }

    /// Writes the layout to a file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), AudioError> {
        self.validate()?;
        std::fs::write(path.as_ref(), self.to_json())
            .map_err(|e| AudioError::io(format!("could not write {}: {e}", path.as_ref().display())))
    }

    /// Reads a layout from a file.
    pub fn load(path: impl AsRef<Path>) -> Result<Layout, AudioError> {
        let path = path.as_ref();
        let size = std::fs::metadata(path)
            .map_err(|e| AudioError::io(format!("could not read {}: {e}", path.display())))?
            .len();
        if size > json::MAX_TEXT as u64 {
            return Err(format!("{} is too large to be a layout ({size} bytes)", path.display()).into());
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| AudioError::io(format!("could not read {}: {e}", path.display())))?;
        Layout::from_json(&text)
    }
}

fn text_field(o: &Json, key: &str, default: &str) -> Result<String, String> {
    match o.get(key) {
        None | Some(Json::Null) => Ok(default.to_string()),
        Some(Json::Str(s)) => Ok(s.clone()),
        Some(_) => Err(format!("\"{key}\" must be text")),
    }
}

fn required_text(o: &Json, key: &str) -> Result<String, String> {
    match o.get(key) {
        Some(Json::Str(s)) => Ok(s.clone()),
        None => Err(format!("\"{key}\" is missing")),
        Some(_) => Err(format!("\"{key}\" must be text")),
    }
}

fn number_field(o: &Json, key: &str, default: f32) -> Result<f32, String> {
    match o.get(key) {
        None => Ok(default),
        Some(Json::Num(n)) => Ok(*n as f32),
        Some(_) => Err(format!("\"{key}\" must be a number")),
    }
}

fn bool_field(o: &Json, key: &str, default: bool) -> Result<bool, String> {
    match o.get(key) {
        None => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("\"{key}\" must be true or false")),
    }
}

/// A whole number from 0 to `max`, or None when it is missing or null.
fn whole_field(o: &Json, key: &str, max: f64) -> Result<Option<f64>, String> {
    match o.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Num(n)) if *n == n.trunc() && (0.0..=max).contains(n) => Ok(Some(*n)),
        Some(_) => Err(format!("\"{key}\" must be a whole number from 0 to {max}, or null")),
    }
}

fn list_field<'a>(o: &'a Json, key: &str) -> Result<&'a [Json], String> {
    match o.get(key) {
        None => Ok(&[]),
        Some(Json::Arr(items)) => Ok(items),
        Some(_) => Err(format!("\"{key}\" must be a list")),
    }
}

struct Pad {
    spec: PadSpec,
    sound: Option<SoundId>,
    /// The voices this pad has started and has not stopped (a voice that is fading out because the pad stopped it is not here).
    voices: Vec<VoiceId>,
}

/// The soundboard. See the module documentation.
pub struct Soundboard {
    name: String,
    pads: Vec<Pad>,
}

fn ms_to_frames(ms: f32, sample_rate: u32) -> usize {
    (ms as f64 / 1000.0 * sample_rate as f64).round() as usize
}

impl Soundboard {
    /// An empty soundboard.
    pub fn new(name: &str) -> Soundboard {
        Soundboard { name: name.to_string(), pads: Vec::new() }
    }

    /// The board's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How many pads it has.
    pub fn pad_count(&self) -> usize {
        self.pads.len()
    }

    /// The settings of a pad.
    pub fn pad(&self, index: usize) -> Option<&PadSpec> {
        self.pads.get(index).map(|p| &p.spec)
    }

    /// Whether a pad has a sound.
    pub fn has_sound(&self, index: usize) -> bool {
        self.pads.get(index).is_some_and(|p| p.sound.is_some())
    }

    /// Adds a pad, loading `sound` into the mixer for it (or none, for a pad that gets its sound later). Returns the pad's number.
    pub fn add_pad(
        &mut self,
        mixer: &mut Mixer,
        spec: PadSpec,
        sound: Option<&AudioBuffer>,
    ) -> Result<usize, AudioError> {
        self.check_new_pad(mixer, &spec)?;
        let sound = sound.map(|s| Mixer::prepare_sound(mixer.sample_rate(), s)).transpose()?;
        self.add_prepared_pad(mixer, spec, sound)
    }

    /// [`Soundboard::add_pad`] with a sound converted before by [`Mixer::prepare_sound`], so that an output's mixer is held
    /// only for a moment.
    ///
    /// ```
    /// use brightkiln::audio::mixer::Mixer;
    /// use brightkiln::audio::output::AudioOutput;
    /// use brightkiln::audio::soundboard::{PadSpec, Soundboard};
    /// use brightkiln::audio::synth::{tone, Waveform};
    /// let output = AudioOutput::start_silent(48000, 2).unwrap();
    /// let blip = tone(Waveform::Sine, 880.0, 0.1, 44100, 0.5).unwrap();
    /// let blip = Mixer::prepare_sound(output.sample_rate(), &blip).unwrap(); // the slow part, with the mixer free
    /// let mut board = Soundboard::new("blips");
    /// let pad = output.with_mixer(|m| board.add_prepared_pad(m, PadSpec::new("blip"), Some(blip))).unwrap();
    /// assert!(board.has_sound(pad));
    /// ```
    pub fn add_prepared_pad(
        &mut self,
        mixer: &mut Mixer,
        spec: PadSpec,
        sound: Option<PreparedSound>,
    ) -> Result<usize, AudioError> {
        self.check_new_pad(mixer, &spec)?;
        let sound = sound.map(|s| mixer.add_prepared(s)).transpose()?;
        self.pads.push(Pad { spec, sound, voices: Vec::new() });
        Ok(self.pads.len() - 1)
    }

    /// Whether a pad with these settings can be added.
    pub(crate) fn check_new_pad(&self, mixer: &Mixer, spec: &PadSpec) -> Result<(), AudioError> {
        spec.validate()?;
        if self.pads.len() >= BK_SOUNDBOARD_MAX_PADS {
            return Err(format!("a soundboard has at most {BK_SOUNDBOARD_MAX_PADS} pads").into());
        }
        if mixer.bus_by_name(&spec.bus).is_none() {
            return Err(format!("the mixer has no bus called \"{}\"", spec.bus).into());
        }
        Ok(())
    }

    /// Gives a pad a new sound (the old one is unloaded, and its voices stop).
    pub fn set_pad_sound(&mut self, mixer: &mut Mixer, index: usize, sound: &AudioBuffer) -> Result<(), AudioError> {
        self.check_pad(index)?;
        let sound = Mixer::prepare_sound(mixer.sample_rate(), sound)?;
        self.set_prepared_pad_sound(mixer, index, sound)
    }

    pub(crate) fn check_pad(&self, index: usize) -> Result<(), AudioError> {
        if index >= self.pads.len() {
            return Err(format!("there is no pad {index}").into());
        }
        Ok(())
    }

    /// [`Soundboard::set_pad_sound`] with a sound converted before by [`Mixer::prepare_sound`], so that an output's mixer
    /// is held only for a moment.
    pub fn set_prepared_pad_sound(
        &mut self,
        mixer: &mut Mixer,
        index: usize,
        sound: PreparedSound,
    ) -> Result<(), AudioError> {
        self.check_pad(index)?;
        let new = mixer.add_prepared(sound)?;
        if let Some(old) = self.pads[index].sound.replace(new) {
            mixer.unload(old);
        }
        self.pads[index].voices.clear();
        Ok(())
    }

    /// Changes a pad's settings (the new settings are checked; if they are not valid nothing changes).
    pub fn update_pad(
        &mut self,
        mixer: &Mixer,
        index: usize,
        change: impl FnOnce(&mut PadSpec),
    ) -> Result<(), AudioError> {
        let pad = self.pads.get_mut(index).ok_or_else(|| format!("there is no pad {index}"))?;
        let mut spec = pad.spec.clone();
        change(&mut spec);
        spec.validate()?;
        if mixer.bus_by_name(&spec.bus).is_none() {
            return Err(format!("the mixer has no bus called \"{}\"", spec.bus).into());
        }
        pad.spec = spec;
        Ok(())
    }

    /// Removes a pad: its voices stop and its sound is unloaded. Later pads move up by one.
    pub fn remove_pad(&mut self, mixer: &mut Mixer, index: usize) -> Result<(), AudioError> {
        if index >= self.pads.len() {
            return Err(format!("there is no pad {index}").into());
        }
        let pad = self.pads.remove(index);
        for v in pad.voices {
            mixer.stop(v, 0);
        }
        if let Some(s) = pad.sound {
            mixer.unload(s);
        }
        Ok(())
    }

    fn prune(&mut self, mixer: &Mixer) {
        for pad in &mut self.pads {
            pad.voices.retain(|v| mixer.is_playing(*v));
        }
    }

    fn stop_voices(&mut self, mixer: &mut Mixer, index: usize) {
        let fade = ms_to_frames(self.pads[index].spec.fade_out_ms, mixer.sample_rate());
        for v in std::mem::take(&mut self.pads[index].voices) {
            mixer.stop(v, fade);
        }
    }

    /// Presses a pad. Returns the voice it started, or None if it started nothing (it has no sound, or it was a loop pad
    /// that this press stopped). An error means the mixer refused: every voice is busy with something more important.
    pub fn press(&mut self, mixer: &mut Mixer, index: usize) -> Result<Option<VoiceId>, AudioError> {
        if index >= self.pads.len() {
            return Err(format!("there is no pad {index}").into());
        }
        self.prune(mixer);
        let spec = self.pads[index].spec.clone();
        if spec.mode == PadMode::Loop && !self.pads[index].voices.is_empty() {
            self.stop_voices(mixer, index);
            return Ok(None);
        }
        if let Some(group) = spec.choke_group {
            for j in 0..self.pads.len() {
                if self.pads[j].spec.choke_group == Some(group) {
                    self.stop_voices(mixer, j);
                }
            }
        }
        let Some(sound) = self.pads[index].sound else { return Ok(None) };
        let fade = ms_to_frames(spec.fade_out_ms, mixer.sample_rate());
        while self.pads[index].voices.len() >= spec.polyphony as usize {
            let oldest = self.pads[index].voices.remove(0);
            mixer.stop(oldest, fade);
        }
        let bus =
            mixer.bus_by_name(&spec.bus).ok_or_else(|| format!("the mixer has no bus called \"{}\"", spec.bus))?;
        let options = PlayOptions {
            volume: spec.volume,
            pan: spec.pan,
            pitch: 2f64.powf(spec.pitch_semitones as f64 / 12.0),
            looping: if spec.mode == PadMode::OneShot { Loop::Off } else { Loop::Forever },
            bus,
            ..PlayOptions::default()
        };
        let voice = mixer.play(sound, &options)?;
        self.pads[index].voices.push(voice);
        Ok(Some(voice))
    }

    /// Releases a pad: a hold pad stops; the others do nothing.
    pub fn release(&mut self, mixer: &mut Mixer, index: usize) -> Result<(), AudioError> {
        if index >= self.pads.len() {
            return Err(format!("there is no pad {index}").into());
        }
        if self.pads[index].spec.mode == PadMode::Hold {
            self.stop_voices(mixer, index);
        }
        Ok(())
    }

    /// Presses every pad bound to this key. Returns which pads were pressed, and the first error if the mixer refused any.
    pub fn press_key(&mut self, mixer: &mut Mixer, key: u32) -> (Vec<usize>, Option<AudioError>) {
        let mut pressed = Vec::new();
        let mut error = None;
        for i in 0..self.pads.len() {
            if self.pads[i].spec.key == Some(key) {
                pressed.push(i);
                if let Err(e) = self.press(mixer, i) {
                    error.get_or_insert(e);
                }
            }
        }
        (pressed, error)
    }

    /// Releases every pad bound to this key.
    pub fn release_key(&mut self, mixer: &mut Mixer, key: u32) {
        for i in 0..self.pads.len() {
            if self.pads[i].spec.key == Some(key) {
                let _ = self.release(mixer, i);
            }
        }
    }

    /// Stops a pad's sound (with the pad's fade-out).
    pub fn stop_pad(&mut self, mixer: &mut Mixer, index: usize) -> Result<(), AudioError> {
        if index >= self.pads.len() {
            return Err(format!("there is no pad {index}").into());
        }
        self.stop_voices(mixer, index);
        Ok(())
    }

    /// Stops every pad.
    pub fn stop_all(&mut self, mixer: &mut Mixer) {
        for i in 0..self.pads.len() {
            self.stop_voices(mixer, i);
        }
    }

    /// Whether the pad is sounding (a pad that has been stopped and is fading out is not counted).
    pub fn is_active(&self, mixer: &Mixer, index: usize) -> bool {
        self.pads.get(index).is_some_and(|p| p.voices.iter().any(|v| mixer.is_playing(*v)))
    }

    /// The soundboard's current setup as a layout: the mixer's buses (their volumes and mutes as they are now) and the pads.
    pub fn layout(&self, mixer: &Mixer) -> Layout {
        let buses = (1..mixer.bus_count())
            .filter_map(|i| mixer.bus_id(i))
            .map(|id| BusSpec {
                name: mixer.bus_name(id).unwrap_or("").to_string(),
                parent: mixer.bus_parent(id).and_then(|p| mixer.bus_name(p)).unwrap_or("master").to_string(),
                volume: mixer.bus_volume(id).unwrap_or(1.0),
                muted: mixer.bus_muted(id).unwrap_or(false),
            })
            .collect();
        Layout {
            name: self.name.clone(),
            master_volume: mixer.bus_volume(BusId::MASTER).unwrap_or(1.0),
            buses,
            pads: self.pads.iter().map(|p| p.spec.clone()).collect(),
        }
    }

    /// Saves the current setup to a file.
    pub fn save(&self, mixer: &Mixer, path: impl AsRef<Path>) -> Result<(), AudioError> {
        self.layout(mixer).save(path)
    }

    /// Builds a soundboard from a layout: creates its buses in `mixer` (they must not clash with buses already there), sets the
    /// master volume, and reads each pad's sound file, found relative to `base_dir`.
    ///
    /// A pad whose file cannot be read is still added, without a sound, so one missing file does not lose the layout; each
    /// such problem comes back in the list of messages. Unless `trusted` is true, a file path must be relative and stay
    /// inside `base_dir` (no `..`, no absolute paths), so a layout from somewhere else cannot point at arbitrary files.
    pub fn build(
        mixer: &mut Mixer,
        layout: &Layout,
        base_dir: &Path,
        trusted: bool,
    ) -> Result<(Soundboard, Vec<String>), AudioError> {
        Soundboard::prepare(mixer.sample_rate(), layout, base_dir, trusted)?.build(mixer)
    }

    /// The slow part of [`Soundboard::build`], which needs no mixer: reads the layout's sound files and converts them for a
    /// mixer that renders at `sample_rate`. [`PreparedBoard::build`] then holds an output's mixer only for a moment.
    pub fn prepare(
        sample_rate: u32,
        layout: &Layout,
        base_dir: &Path,
        trusted: bool,
    ) -> Result<PreparedBoard, AudioError> {
        layout.validate()?;
        let mut samples = 0;
        let mut sound = |spec: &PadSpec| {
            if spec.file.is_empty() {
                return PadSound::None;
            }
            match resolve(base_dir, &spec.file, trusted).and_then(|p| decode_file(&p).map_err(|e| e.message)) {
                Err(e) => PadSound::Unread(e),
                Ok(b) => match Mixer::prepare_sound(sample_rate, &b) {
                    Err(e) => PadSound::Refused(e),
                    // no mixer takes more than this: do not hold more
                    Ok(s) if samples + s.samples() > BK_MIXER_MAX_TOTAL_SAMPLES => {
                        PadSound::Refused(Mixer::too_much_sound(BK_MIXER_MAX_TOTAL_SAMPLES))
                    }
                    Ok(s) => {
                        samples += s.samples();
                        PadSound::Ready(s)
                    }
                },
            }
        };
        let sounds = layout.pads.iter().map(&mut sound).collect();
        Ok(PreparedBoard { layout: layout.clone(), sounds })
    }

    /// Reads a layout file and builds the soundboard from it (see [`Soundboard::build`]); sound files are found next to it.
    pub fn load(
        mixer: &mut Mixer,
        path: impl AsRef<Path>,
        trusted: bool,
    ) -> Result<(Soundboard, Vec<String>), AudioError> {
        let path = path.as_ref();
        let layout = Layout::load(path)?;
        let base = path.parent().map_or_else(PathBuf::new, |p| p.to_path_buf());
        Soundboard::build(mixer, &layout, &base, trusted)
    }
}

/// A layout whose sounds are read and converted, made by [`Soundboard::prepare`].
pub struct PreparedBoard {
    layout: Layout,
    /// One for each of the layout's pads.
    sounds: Vec<PadSound>,
}

enum PadSound {
    None,
    Ready(PreparedSound),
    /// The file could not be read.
    Unread(String),
    /// It was read, and is no sound for a mixer.
    Refused(AudioError),
}

impl PreparedBoard {
    /// Builds the soundboard in `mixer` (of the sample rate it was prepared for): the rest of [`Soundboard::build`].
    pub fn build(self, mixer: &mut Mixer) -> Result<(Soundboard, Vec<String>), AudioError> {
        let layout = self.layout;
        mixer.set_master_volume(layout.master_volume)?;
        for b in &layout.buses {
            let parent = mixer
                .bus_by_name(&b.parent)
                .ok_or_else(|| format!("bus \"{}\": the mixer has no bus called \"{}\"", b.name, b.parent))?;
            let id = mixer.add_bus(&b.name, parent)?;
            mixer.set_bus_volume(id, b.volume)?;
            mixer.set_bus_muted(id, b.muted)?;
        }
        let mut board = Soundboard::new(&layout.name);
        let mut problems = Vec::new();
        for (spec, sound) in layout.pads.into_iter().zip(self.sounds) {
            let added = match sound {
                PadSound::None => board.add_prepared_pad(mixer, spec.clone(), None),
                PadSound::Ready(s) => board.add_prepared_pad(mixer, spec.clone(), Some(s)),
                PadSound::Unread(e) => {
                    problems.push(format!("pad \"{}\": {e}", spec.name));
                    board.add_prepared_pad(mixer, spec.clone(), None)
                }
                PadSound::Refused(e) => Err(e),
            };
            if let Err(e) = added {
                problems.push(format!("pad \"{}\" has no sound: {e}", spec.name));
                board.add_prepared_pad(mixer, spec, None)?;
            }
        }
        Ok((board, problems))
    }
}

fn resolve(base: &Path, file: &str, trusted: bool) -> Result<PathBuf, String> {
    let p = Path::new(file);
    if !trusted && !p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(format!(
            "the file \"{file}\" is not allowed: a path must be relative and stay inside the layout's folder"
        ));
    }
    Ok(base.join(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::{encode_wav, WavFormat};

    fn dc(frames: usize, v: f32) -> AudioBuffer {
        AudioBuffer::from_samples(44100, 1, vec![v; frames]).unwrap()
    }
    fn mixer() -> Mixer {
        Mixer::new(44100, 1).unwrap()
    }
    /// A pad that stops at once (no fade), so what is playing can be counted exactly.
    fn pad(name: &str) -> PadSpec {
        let mut p = PadSpec::new(name);
        p.fade_out_ms = 0.0;
        p
    }
    fn render(m: &mut Mixer, frames: usize) -> Vec<f32> {
        m.render(frames).unwrap().into_samples()
    }
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }
    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brightkiln_soundboard_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_layout() -> Layout {
        let mut l = Layout::new("Drum kit \u{2014} \u{0442}\u{0435}\u{0441}\u{0442} \u{1F39B}");
        l.master_volume = 0.8;
        l.buses = vec![
            BusSpec { name: "drums".into(), parent: "master".into(), volume: 0.9, muted: false },
            BusSpec { name: "fx".into(), parent: "drums".into(), volume: 0.25, muted: true },
            BusSpec { name: "music".into(), parent: "master".into(), volume: 1.0 / 3.0, muted: false },
        ];
        let mut kick = PadSpec::new("kick");
        kick.file = "sounds/kick.wav".into();
        kick.key = Some(32);
        kick.polyphony = 1;
        kick.bus = "drums".into();
        kick.fade_out_ms = 0.0;
        let mut closed = PadSpec::new("hat closed");
        closed.key = Some(70);
        closed.choke_group = Some(1);
        closed.polyphony = 2;
        closed.bus = "drums".into();
        closed.fade_out_ms = 20.5;
        let mut open = PadSpec::new("hat open");
        open.choke_group = Some(1);
        open.pitch_semitones = -3.5;
        open.bus = "fx".into();
        let mut looped = PadSpec::new("loop \"quoted\" \\ name");
        looped.mode = PadMode::Loop;
        looped.bus = "music".into();
        looped.volume = 0.1;
        looped.pan = -0.25;
        looped.file = "music/loop.ogg".into();
        let mut held = PadSpec::new("held");
        held.mode = PadMode::Hold;
        held.key = Some(u32::MAX);
        held.choke_group = Some(255);
        held.polyphony = 32;
        held.volume = 16.0;
        held.pan = 1.0;
        held.pitch_semitones = 48.0;
        held.fade_out_ms = 10_000.0;
        l.pads = vec![kick, closed, open, looped, held];
        l
    }

    #[test]
    fn a_one_shot_pad_plays_its_sound_through_and_ignores_the_release() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let i = b.add_pad(&mut m, pad("kick"), Some(&dc(200, 0.5))).unwrap();
        assert!(b.press(&mut m, i).unwrap().is_some() && b.is_active(&m, i));
        b.release(&mut m, i).unwrap();
        assert!(
            render(&mut m, 100).iter().all(|&x| x == 0.5) && b.is_active(&m, i),
            "a release does nothing to a one-shot"
        );
        render(&mut m, 200);
        assert!(!b.is_active(&m, i), "it ended by itself");
    }

    #[test]
    fn polyphony_limits_how_many_copies_play_and_the_oldest_goes() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let mut p = pad("snare");
        p.polyphony = 2;
        let i = b.add_pad(&mut m, p, Some(&dc(100_000, 0.1))).unwrap();
        let mut started = Vec::new();
        for _ in 0..3 {
            started.push(b.press(&mut m, i).unwrap().unwrap());
            render(&mut m, 10);
        }
        assert_eq!(m.voice_count(), 2);
        assert!(
            !m.is_playing(started[0]) && m.is_playing(started[1]) && m.is_playing(started[2]),
            "the oldest copy is the one that goes"
        );
        assert!(near(render(&mut m, 10)[5], 0.2));
        // with a fade, the voice being replaced is still sounding for a moment but no longer counts against the limit
        let mut p = PadSpec::new("tom");
        p.polyphony = 1;
        let j = b.add_pad(&mut m, p, Some(&dc(100_000, 0.5))).unwrap();
        m.stop_all(0);
        b.press(&mut m, j).unwrap();
        render(&mut m, 100);
        b.press(&mut m, j).unwrap();
        assert_eq!(m.voice_count(), 2, "the old one is fading out");
        render(&mut m, 600);
        assert_eq!(m.voice_count(), 1);
        assert!(near(render(&mut m, 10)[5], 0.5));
    }

    #[test]
    fn pads_in_a_choke_group_silence_each_other_and_themselves() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let mut open = pad("open");
        open.choke_group = Some(1);
        let mut closed = pad("closed");
        closed.choke_group = Some(1);
        let mut crash = pad("crash");
        crash.choke_group = Some(2);
        let mut other = pad("other");
        other.polyphony = 4;
        let sound = dc(100_000, 0.1);
        let ids: Vec<usize> =
            [open, closed, crash, other].into_iter().map(|p| b.add_pad(&mut m, p, Some(&sound)).unwrap()).collect();
        let (open, closed, crash, other) = (ids[0], ids[1], ids[2], ids[3]);
        b.press(&mut m, open).unwrap();
        b.press(&mut m, crash).unwrap();
        b.press(&mut m, other).unwrap();
        render(&mut m, 10);
        assert_eq!(m.voice_count(), 3);
        b.press(&mut m, closed).unwrap();
        assert!(
            !b.is_active(&m, open) && b.is_active(&m, closed) && b.is_active(&m, crash) && b.is_active(&m, other),
            "only the same group"
        );
        assert_eq!(m.voice_count(), 3);
        b.press(&mut m, closed).unwrap();
        assert_eq!(m.voice_count(), 3, "a pad chokes itself too, so it never doubles up");
    }

    #[test]
    fn a_loop_pad_toggles_and_a_hold_pad_plays_while_held() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let mut lp = pad("loop");
        lp.mode = PadMode::Loop;
        let mut hold = pad("hold");
        hold.mode = PadMode::Hold;
        let l = b.add_pad(&mut m, lp, Some(&dc(100, 0.25))).unwrap();
        let h = b.add_pad(&mut m, hold, Some(&dc(100, 0.5))).unwrap();
        assert!(b.press(&mut m, l).unwrap().is_some());
        assert!(render(&mut m, 1000).iter().all(|&x| x == 0.25), "far past the length of the sound: it loops");
        assert_eq!(b.press(&mut m, l).unwrap(), None, "the second press stops it");
        assert!(render(&mut m, 10).iter().all(|&x| x == 0.0) && !b.is_active(&m, l));
        assert!(b.press(&mut m, l).unwrap().is_some() && b.is_active(&m, l), "and the third starts it again");
        m.stop_all(0);
        assert!(!b.is_active(&m, l));
        assert!(
            b.press(&mut m, l).unwrap().is_some(),
            "a loop that was stopped behind the pad's back starts again, it does not toggle off"
        );
        b.stop_pad(&mut m, l).unwrap();
        b.press(&mut m, h).unwrap();
        assert!(render(&mut m, 1000).iter().all(|&x| x == 0.5) && b.is_active(&m, h));
        b.release(&mut m, h).unwrap();
        assert!(render(&mut m, 10).iter().all(|&x| x == 0.0) && !b.is_active(&m, h), "the release stops it");
    }

    #[test]
    fn keys_press_every_pad_bound_to_them() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let mut a = pad("a");
        a.key = Some(7);
        let mut c = pad("c");
        c.key = Some(7);
        c.mode = PadMode::Hold;
        let mut d = pad("d");
        d.key = Some(8);
        for p in [a, c, d] {
            b.add_pad(&mut m, p, Some(&dc(100_000, 0.1))).unwrap();
        }
        assert_eq!(b.press_key(&mut m, 7), (vec![0, 1], None));
        assert_eq!(b.press_key(&mut m, 99), (vec![], None));
        assert_eq!(m.voice_count(), 2);
        b.release_key(&mut m, 7);
        assert!(b.is_active(&m, 0) && !b.is_active(&m, 1), "the release reached the hold pad only");
        b.stop_all(&mut m);
        render(&mut m, 10);
        assert_eq!(m.voice_count(), 0);
    }

    #[test]
    fn pad_settings_reach_the_sound() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let sfx = m.add_bus("sfx", BusId::MASTER).unwrap();
        m.set_bus_volume(sfx, 0.5).unwrap();
        let mut up = pad("octave up");
        up.pitch_semitones = 12.0;
        let mut down = pad("octave down");
        down.pitch_semitones = -12.0;
        let mut routed = pad("routed");
        routed.bus = "sfx".into();
        routed.volume = 0.5;
        let (u, d, r) = (
            b.add_pad(&mut m, up, Some(&dc(1000, 0.5))).unwrap(),
            b.add_pad(&mut m, down, Some(&dc(1000, 0.5))).unwrap(),
            b.add_pad(&mut m, routed, Some(&dc(1000, 0.5))).unwrap(),
        );
        b.press(&mut m, u).unwrap();
        render(&mut m, 499);
        assert!(b.is_active(&m, u));
        render(&mut m, 10);
        assert!(!b.is_active(&m, u), "an octave up is twice as fast");
        b.press(&mut m, d).unwrap();
        render(&mut m, 1500);
        assert!(b.is_active(&m, d), "an octave down is half as fast");
        m.stop_all(0);
        b.press(&mut m, r).unwrap();
        assert!(near(render(&mut m, 10)[5], 0.5 * 0.5 * 0.5), "pad volume times bus volume");
    }

    #[test]
    fn a_pad_without_a_sound_is_quiet_until_it_gets_one() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let i = b.add_pad(&mut m, pad("empty"), None).unwrap();
        assert!(!b.has_sound(i) && b.press(&mut m, i).unwrap().is_none());
        b.set_pad_sound(&mut m, i, &dc(50, 0.5)).unwrap();
        assert!(b.has_sound(i) && b.press(&mut m, i).unwrap().is_some());
        b.set_pad_sound(&mut m, i, &dc(500, 0.25)).unwrap();
        assert!(!b.is_active(&m, i), "a new sound stops the old one's voices");
        b.press(&mut m, i).unwrap();
        assert!(near(render(&mut m, 10)[5], 0.25));
    }

    #[test]
    fn when_the_mixer_refuses_the_error_says_why() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let i = b.add_pad(&mut m, pad("a"), Some(&dc(1000, 0.5))).unwrap();
        m.set_max_voices(1).unwrap();
        let id = m.load(&dc(1000, 0.5)).unwrap();
        m.play(id, &PlayOptions { priority: 255, ..PlayOptions::default() }).unwrap();
        assert!(b.press(&mut m, i).unwrap_err().message.contains("more important"));
        assert_eq!(b.press_key(&mut m, 1), (vec![], None));
    }

    #[test]
    fn pad_numbers_and_settings_are_checked() {
        let (mut m, mut b) = (mixer(), Soundboard::new("t"));
        let i = b.add_pad(&mut m, pad("a"), Some(&dc(1000, 0.5))).unwrap();
        assert!(
            b.press(&mut m, 5).is_err()
                && b.release(&mut m, 5).is_err()
                && b.stop_pad(&mut m, 5).is_err()
                && b.remove_pad(&mut m, 5).is_err()
        );
        assert!(b.set_pad_sound(&mut m, 5, &dc(10, 0.1)).is_err() && b.update_pad(&m, 5, |_| {}).is_err());
        assert!(
            b.update_pad(&m, i, |p| p.volume = 17.0).is_err()
                && b.update_pad(&m, i, |p| p.bus = "nope".into()).is_err()
        );
        assert_eq!(b.pad(i).unwrap().volume, 1.0, "a refused change changes nothing");
        b.update_pad(&m, i, |p| {
            p.volume = 0.5;
            p.mode = PadMode::Hold;
        })
        .unwrap();
        assert_eq!((b.pad(i).unwrap().volume, b.pad(i).unwrap().mode), (0.5, PadMode::Hold));
        assert!(b.add_pad(&mut m, PadSpec { bus: "nope".into(), ..pad("x") }, None).is_err());
        assert!(b.add_pad(&mut m, PadSpec { polyphony: 0, ..pad("x") }, None).is_err());
        b.press(&mut m, i).unwrap();
        let sound_id = b.pads[i].sound.unwrap();
        assert!(m.sound_frames(sound_id).is_some());
        b.remove_pad(&mut m, i).unwrap();
        assert_eq!((b.pad_count(), m.voice_count()), (0, 0));
        assert!(m.sound_frames(sound_id).is_none(), "its sound is unloaded");
        for n in 0..BK_SOUNDBOARD_MAX_PADS {
            b.add_pad(&mut m, pad(&format!("p{n}")), None).unwrap();
        }
        assert!(b.add_pad(&mut m, pad("one too many"), None).unwrap_err().message.contains("at most"));
    }

    #[test]
    fn a_layout_survives_being_written_and_read() {
        let l = sample_layout();
        l.validate().unwrap();
        let text = l.to_json();
        assert!(text.contains("\"format\": \"brightkiln-soundboard\"") && text.contains("\"version\": 1"), "{text}");
        assert_eq!(Layout::from_json(&text).unwrap(), l);
        assert!(
            text.contains("\"volume\": 0.8,") || text.contains("\"master_volume\": 0.8"),
            "numbers are written the short way"
        );
        assert_eq!(Layout::from_json(&Layout::new("").to_json()).unwrap(), Layout::new(""));
    }

    #[test]
    fn a_layout_that_does_not_make_sense_is_refused_with_the_reason() {
        type Break = Box<dyn Fn(&mut Layout)>;
        let cases: Vec<(&str, Break, &str)> = vec![
            ("duplicate bus", Box::new(|l| l.buses[1].name = "drums".into()), "another bus with this name"),
            ("a bus called master", Box::new(|l| l.buses[0].name = "master".into()), "master bus"),
            ("an unnamed bus", Box::new(|l| l.buses[0].name = String::new()), "1 to 64"),
            ("a parent that is not there", Box::new(|l| l.buses[0].parent = "ghost".into()), "ghost"),
            ("a parent listed after", Box::new(|l| l.buses[0].parent = "music".into()), "listed before"),
            ("a bus volume", Box::new(|l| l.buses[0].volume = 17.0), "volume"),
            (
                "a pad on a bus that is not there",
                Box::new(|l| l.pads[0].bus = "ghost".into()),
                "no bus called \"ghost\"",
            ),
            ("polyphony zero", Box::new(|l| l.pads[0].polyphony = 0), "polyphony"),
            ("polyphony too big", Box::new(|l| l.pads[0].polyphony = 33), "polyphony"),
            ("volume", Box::new(|l| l.pads[0].volume = 16.5), "volume"),
            ("negative volume", Box::new(|l| l.pads[0].volume = -0.1), "volume"),
            ("pan", Box::new(|l| l.pads[0].pan = 1.5), "pan"),
            ("pitch", Box::new(|l| l.pads[0].pitch_semitones = 49.0), "semitones"),
            ("fade", Box::new(|l| l.pads[0].fade_out_ms = -1.0), "fade-out"),
            ("long fade", Box::new(|l| l.pads[0].fade_out_ms = 10_001.0), "fade-out"),
            ("NaN", Box::new(|l| l.pads[0].pan = f32::NAN), "pan"),
            ("an unnamed pad", Box::new(|l| l.pads[0].name = String::new()), "pad name"),
            ("a very long name", Box::new(|l| l.pads[0].name = "x".repeat(65)), "pad name"),
            ("a very long path", Box::new(|l| l.pads[0].file = "x".repeat(1025)), "path"),
            ("master volume", Box::new(|l| l.master_volume = 17.0), "master volume"),
            ("too many pads", Box::new(|l| l.pads = vec![PadSpec::new("p"); BK_SOUNDBOARD_MAX_PADS + 1]), "at most"),
            (
                "too many buses",
                Box::new(|l| {
                    l.buses = (0..BK_MIXER_MAX_BUSES)
                        .map(|i| BusSpec { name: format!("b{i}"), parent: "master".into(), volume: 1.0, muted: false })
                        .collect()
                }),
                "buses",
            ),
        ];
        for (what, change, expected) in cases {
            let mut l = sample_layout();
            change(&mut l);
            let e = l.validate().expect_err(what);
            assert!(e.message.contains(expected), "{what}: {e}");
            assert!(
                l.save(std::env::temp_dir().join("brightkiln_never_written.json")).is_err(),
                "{what}: an invalid layout is not saved"
            );
        }
    }

    #[test]
    fn text_that_is_not_a_layout_is_refused_with_the_reason() {
        let ok = |pads: &str| format!("{{\"format\": \"brightkiln-soundboard\", \"version\": 1, \"pads\": {pads}}}");
        for (text, expected) in [
            ("[]".to_string(), "top level"),
            ("{\"version\": 1}".to_string(), "not a soundboard layout"),
            ("{\"format\": \"something else\", \"version\": 1}".to_string(), "not a soundboard layout"),
            ("{\"format\": \"brightkiln-soundboard\"}".to_string(), "\"version\""),
            ("{\"format\": \"brightkiln-soundboard\", \"version\": 2}".to_string(), "newer version"),
            ("{\"format\": \"brightkiln-soundboard\", \"version\": 0}".to_string(), "\"version\""),
            ("{\"format\": \"brightkiln-soundboard\", \"version\": 1.5}".to_string(), "\"version\""),
            (
                "{\"format\": \"brightkiln-soundboard\", \"version\": 1, \"pads\": 5}".to_string(),
                "\"pads\" must be a list",
            ),
            (ok("[{}]"), "\"name\" is missing"),
            (ok("[{\"name\": 5}]"), "must be text"),
            (ok("[{\"name\": \"a\", \"mode\": \"toggle\"}]"), "one-shot"),
            (ok("[{\"name\": \"a\", \"volume\": true}]"), "must be a number"),
            (ok("[{\"name\": \"a\", \"polyphony\": 1.5}]"), "whole number"),
            (ok("[{\"name\": \"a\", \"key\": -1}]"), "whole number"),
            (ok("[{\"name\": \"a\", \"key\": 1e12}]"), "whole number"),
            (ok("[{\"name\": \"a\", \"choke_group\": 256}]"), "whole number"),
            (ok("[{\"name\": \"a\", \"bus\": \"ghost\"}]"), "ghost"),
            (ok("[{\"name\": \"a\", \"muted\": 1}, ]"), "line 1"),
            (
                "{\"format\": \"brightkiln-soundboard\", \"version\": 1, \"buses\": [{\"parent\": \"master\"}]}"
                    .to_string(),
                "bus 1",
            ),
            (
                "{\"format\": \"brightkiln-soundboard\", \"version\": 1, \"buses\": [{\"name\": \"a\", \"muted\": 1}]}"
                    .to_string(),
                "true or false",
            ),
        ] {
            let e = Layout::from_json(&text).expect_err(&text);
            assert!(e.message.contains(expected), "{text}\n  -> {e}");
        }
    }

    #[test]
    fn a_layout_missing_things_or_with_extras_still_loads() {
        let minimal = Layout::from_json("{\"format\": \"brightkiln-soundboard\", \"version\": 1}").unwrap();
        assert_eq!(minimal, Layout::new(""));
        let l = Layout::from_json(
            "{\"format\": \"brightkiln-soundboard\", \"version\": 1, \"future\": [1, 2], \"pads\": [{\"name\": \"a\", \"colour\": \"red\", \"key\": null}]}",
        )
        .unwrap();
        assert_eq!(l.pads, vec![PadSpec::new("a")], "unknown fields are ignored and the usual values fill the gaps");
    }

    /// Fixed in 0.36: pads' files were read through a lossy text form of their path, so a layout in a folder
    /// whose name is not UTF-8 loaded without its sounds.
    #[cfg(unix)]
    #[test]
    fn a_layout_in_a_folder_whose_name_is_not_utf8_reads_its_sounds() {
        use std::os::unix::ffi::OsStrExt;
        let dir = temp_dir("raw");
        let sub = dir.join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        if std::fs::create_dir_all(&sub).is_err() {
            return; // macOS takes UTF-8 names only
        }
        std::fs::write(sub.join("kick.wav"), encode_wav(&dc(300, 0.5), WavFormat::Float32).unwrap()).unwrap();
        let mut l = Layout::new("raw");
        let mut p = PadSpec::new("kick");
        p.file = "kick.wav".to_string();
        l.pads.push(p);
        let path = sub.join("kit.json");
        l.save(&path).unwrap();
        let mut m = mixer();
        let (board, problems) = Soundboard::load(&mut m, &path, false).unwrap();
        assert!(board.has_sound(0) && problems.is_empty(), "{problems:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn layouts_load_from_files_and_files_cannot_reach_outside_their_folder() {
        let dir = temp_dir("files");
        let sub = dir.join("sub");
        std::fs::create_dir_all(sub.join("sounds")).unwrap();
        let wav = encode_wav(&dc(300, 0.5), WavFormat::Float32).unwrap();
        std::fs::write(sub.join("sounds/kick.wav"), &wav).unwrap();
        std::fs::write(dir.join("outside.wav"), &wav).unwrap();
        let absolute = sub.join("sounds/kick.wav").to_string_lossy().to_string();
        let mut l = Layout::new("files");
        for (name, file) in [
            ("kick", "sounds/kick.wav"),
            ("dot", "./sounds/kick.wav"),
            ("missing", "sounds/none.wav"),
            ("escape", "../outside.wav"),
            ("absolute", absolute.as_str()),
            ("none", ""),
        ] {
            let mut p = PadSpec::new(name);
            p.file = file.to_string();
            l.pads.push(p);
        }
        let path = sub.join("kit.json");
        l.save(&path).unwrap();
        assert_eq!(Layout::load(&path).unwrap(), l);

        let mut m = mixer();
        let (board, problems) = Soundboard::load(&mut m, &path, false).unwrap();
        assert_eq!(board.pad_count(), 6, "every pad is kept, even those without a sound");
        assert_eq!((0..6).map(|i| board.has_sound(i)).collect::<Vec<_>>(), [true, true, false, false, false, false]);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(
            problems.iter().any(|p| p.contains("missing")) && problems.iter().any(|p| p.contains("not allowed")),
            "{problems:?}"
        );
        let mut m = mixer();
        let (board, problems) = Soundboard::load(&mut m, &path, true).unwrap();
        assert_eq!(
            (0..6).map(|i| board.has_sound(i)).collect::<Vec<_>>(),
            [true, true, false, true, true, false],
            "trusted: outside and absolute paths are read"
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(Layout::load(sub.join("nope.json")).is_err());
        std::fs::write(sub.join("big.json"), vec![b' '; json::MAX_TEXT + 1]).unwrap();
        assert!(Layout::load(sub.join("big.json")).unwrap_err().message.contains("too large"));
        std::fs::write(sub.join("bad.json"), "{\"format\": ").unwrap();
        assert!(Layout::load(sub.join("bad.json")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_built_soundboard_describes_itself_as_the_layout_it_came_from() {
        let mut l = sample_layout();
        for p in &mut l.pads {
            p.file.clear(); // no files to read here
        }
        let mut m = mixer();
        let (mut board, problems) = Soundboard::build(&mut m, &l, Path::new("."), false).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(board.layout(&m), l);
        assert_eq!((m.bus_count(), m.bus_muted(m.bus_by_name("fx").unwrap())), (4, Some(true)));
        m.set_bus_volume(m.bus_by_name("music").unwrap(), 0.5).unwrap();
        board.update_pad(&m, 0, |p| p.volume = 0.25).unwrap();
        let now = board.layout(&m);
        assert_eq!(
            (now.buses[2].volume, now.pads[0].volume),
            (0.5, 0.25),
            "it reports how things are now, not how they started"
        );
        let (mut m2, mut b2) = (mixer(), Soundboard::new("x"));
        m2.add_bus("drums", BusId::MASTER).unwrap();
        assert!(
            Soundboard::build(&mut m2, &l, Path::new("."), false).is_err(),
            "buses that clash with the mixer's are refused"
        );
        assert!(b2.add_pad(&mut m2, pad("a"), None).is_ok());
    }

    #[test]
    fn a_soundboard_saved_from_a_mixer_loads_into_another() {
        let dir = temp_dir("roundtrip");
        std::fs::write(dir.join("a.wav"), encode_wav(&dc(400, 0.5), WavFormat::Pcm16).unwrap()).unwrap();
        let (mut m, mut b) = (mixer(), Soundboard::new("saved"));
        let fx = m.add_bus("fx", BusId::MASTER).unwrap();
        m.set_bus_volume(fx, 0.5).unwrap();
        let mut p = pad("a");
        p.file = "a.wav".into();
        p.bus = "fx".into();
        p.key = Some(65);
        b.add_pad(&mut m, p, Some(&dc(400, 0.5))).unwrap();
        b.save(&m, dir.join("kit.json")).unwrap();
        let mut m2 = mixer();
        let (mut b2, problems) = Soundboard::load(&mut m2, dir.join("kit.json"), false).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(b2.press_key(&mut m2, 65).0, vec![0]);
        assert!(near(render(&mut m2, 10)[5], 0.25), "the file, the bus and the key all came back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_random_sequence_of_presses_never_breaks_the_soundboard() {
        let mut seed = 0x1234_5678_9ABCu64;
        let mut rand = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let (mut m, mut b) = (mixer(), Soundboard::new("chaos"));
        m.set_max_voices(6).unwrap();
        m.set_limiter(true, 0.9, 0.05).unwrap();
        let bus = m.add_bus("sfx", BusId::MASTER).unwrap();
        let _ = bus;
        for step in 0..1500 {
            let n = b.pad_count() as u64;
            match rand(14) {
                0 | 1 => {
                    let mut p = PadSpec::new(&format!("p{step}"));
                    p.mode = [PadMode::OneShot, PadMode::Loop, PadMode::Hold][rand(3) as usize];
                    p.polyphony = 1 + rand(4) as u32;
                    p.choke_group = if rand(3) == 0 { Some(rand(3) as u8) } else { None };
                    p.key = if rand(2) == 0 { Some(rand(5) as u32) } else { None };
                    p.fade_out_ms = [0.0, 5.0, 50.0][rand(3) as usize];
                    p.pitch_semitones = rand(25) as f32 - 12.0;
                    p.pan = (rand(21) as f32 - 10.0) / 10.0;
                    p.bus = if rand(2) == 0 { "master".into() } else { "sfx".into() };
                    let sound = dc(50 + rand(3000) as usize, 0.3);
                    let _ = b.add_pad(&mut m, p, if rand(8) == 0 { None } else { Some(&sound) });
                }
                2..=5 => {
                    let _ = b.press(&mut m, rand(n + 1) as usize);
                }
                6 | 7 => {
                    let _ = b.release(&mut m, rand(n + 1) as usize);
                }
                8 => {
                    b.press_key(&mut m, rand(5) as u32);
                }
                9 => b.release_key(&mut m, rand(5) as u32),
                10 => {
                    let _ = b.stop_pad(&mut m, rand(n + 1) as usize);
                }
                11 => {
                    if rand(10) == 0 {
                        b.stop_all(&mut m);
                    } else if n > 0 && rand(5) == 0 {
                        let _ = b.remove_pad(&mut m, rand(n) as usize);
                    }
                }
                _ => {
                    let out = render(&mut m, rand(1500) as usize);
                    assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 0.9), "step {step}");
                    assert!(m.voice_count() <= 6);
                }
            }
        }
        let l = b.layout(&m);
        assert!(
            l.validate().is_ok() && Layout::from_json(&l.to_json()).unwrap() == l,
            "whatever happened, the layout is still a valid layout"
        );
    }
}
