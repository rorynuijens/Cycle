//! The bundled sounds: one Ogg Vorbis loop per bed and a few takes per call,
//! compiled in, and decoded only when a ride first needs them.
//!
//! Where each recording came from is in `data/sounds/CREDITS.md`.
//!
//! The rider's own sounds, in [`paths::sounds_dir`], play in their place when
//! they are there and play well. They are generated with ElevenLabs and stay
//! on the rider's machine: the terms forbid handing the files on, so they are
//! never committed (`docs/decisions/audio.md`).

use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lewton::inside_ogg::OggStreamReader;

use super::mix::{CHANNELS, RATE};
use crate::data::ambience::{Bed, Call, BED_COUNT};
use crate::data::paths;

/// The loop for `bed`, as the file bundled with the app: for a local-only
/// bed, its [`Bed::fallback`]'s.
pub fn ogg(bed: Bed) -> &'static [u8] {
    match bed.fallback() {
        Bed::Cicadas => include_bytes!("../../data/sounds/cicadas.ogg"),
        Bed::Alpine => include_bytes!("../../data/sounds/alpine.ogg"),
        _ => include_bytes!("../../data/sounds/wind.ogg"),
    }
}

/// Takes of a call, as the files bundled with the app.
macro_rules! takes {
    ($call:literal, $($n:literal),+) => {
        &[$(include_bytes!(concat!("../../data/sounds/calls/", $call, "_", $n, ".ogg"))),+]
    };
}

/// The takes of `call`, as the files bundled with the app.
pub fn takes(call: Call) -> &'static [&'static [u8]] {
    match call {
        Call::Goat => takes!("goat", 1, 2, 3, 4, 5, 6),
        Call::Gull => takes!("gull", 1, 2, 3, 4, 5, 6, 7),
        Call::Eagle => takes!("eagle", 1, 2, 3, 4),
        Call::Hawk => takes!("hawk", 1, 2, 3, 4, 5),
        Call::Elk => takes!("elk", 1, 2, 3),
        Call::Raven => takes!("raven", 1, 2, 3),
        Call::Songbird => takes!("songbird", 1, 2, 3, 4, 5, 6),
        Call::Blackbird => takes!("blackbird", 1, 2, 3),
        Call::Rail => takes!("rail", 1, 2, 3, 4),
        Call::Frog => takes!("frog", 1, 2, 3, 4),
        Call::Crane => takes!("crane", 1, 2, 3),
        Call::Goose => takes!("goose", 1, 2, 3),
        Call::Loon => takes!("loon", 1, 2, 3, 4),
        // Local only: heard from the rider's own takes, or not at all.
        _ => &[],
    }
}

/// A local sound file larger than this is refused unread: a 2-minute stereo
/// Vorbis loop is well under 4 MB.
pub const MAX_LOCAL_BYTES: u64 = 8 * 1024 * 1024;

/// At most this many local takes of one call are looked for.
const MAX_LOCAL_TAKES: usize = 12;

/// A local loop must be at least this long, or its turn round is heard.
const MIN_LOCAL_LOOP_S: f32 = 10.0;

/// A local take must be this long, in seconds: a call, not a bed.
const LOCAL_TAKE_S: std::ops::RangeInclusive<f32> = 0.3..=8.0;

/// Whether a local sound has been played since the app started: the About
/// dialog then credits ElevenLabs. Set off the main thread, read on it, so
/// the dialog never touches the disk.
static LOCAL_IN_USE: AtomicBool = AtomicBool::new(false);

/// Whether any of the rider's own sounds has played this session.
pub fn local_in_use() -> bool {
    LOCAL_IN_USE.load(Ordering::Relaxed)
}

/// How a bed or call is named in file names: its name in `biomes.json`.
fn key(sound: impl serde::Serialize) -> String {
    serde_json::to_value(sound)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The loop to play for `bed`, decoded: the rider's own file in
/// [`paths::sounds_dir`] when there is a good one, else the bundled one.
/// Blocking file I/O: call it off the main thread.
pub fn bed_pcm(bed: Bed) -> Result<Arc<[i16]>, DecodeError> {
    bed_pcm_in(&paths::sounds_dir(), bed)
}

fn bed_pcm_in(dir: &Path, bed: Bed) -> Result<Arc<[i16]>, DecodeError> {
    if let Some(pcm) = local_bed(dir, bed) {
        LOCAL_IN_USE.store(true, Ordering::Relaxed);
        return Ok(pcm);
    }
    decode(ogg(bed))
}

/// The rider's own loop for `bed`, if there is one that plays well.
fn local_bed(dir: &Path, bed: Bed) -> Option<Arc<[i16]>> {
    let name = key(bed);
    let bytes = read_local(&dir.join(format!("{name}.ogg")))?;
    let pcm = match decode(&bytes) {
        Ok(pcm) => pcm,
        Err(e) => {
            tracing::warn!("The local {name} loop would not decode, using the bundled one: {e}");
            return None;
        }
    };
    let seconds = pcm.len() as f32 / (RATE as f32 * CHANNELS as f32);
    if seconds < MIN_LOCAL_LOOP_S {
        tracing::warn!("The local {name} loop is {seconds:.1} s, too short: using the bundled one");
        return None;
    }
    if seam_clicks(&pcm) {
        tracing::warn!("The local {name} loop clicks where it joins: using the bundled one");
        return None;
    }
    Some(pcm)
}

/// Which beds the rider has a sound of their own for, by `Bed as usize`:
/// a file there, of a size that could be one. Whether it plays well is
/// found out when it is decoded. Blocking file I/O: call it off the main
/// thread.
pub fn local_beds() -> [bool; BED_COUNT] {
    local_beds_in(&paths::sounds_dir())
}

fn local_beds_in(dir: &Path) -> [bool; BED_COUNT] {
    Bed::ALL.map(|bed| {
        std::fs::metadata(dir.join(format!("{}.ogg", key(bed))))
            .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= MAX_LOCAL_BYTES)
    })
}

/// The takes to play for `call`, decoded: the rider's own takes in
/// [`paths::sounds_dir`] when there are any good ones, else the bundled ones.
/// A take that will not decode is left out, said once. Blocking file I/O:
/// call it off the main thread.
pub fn call_pcms(call: Call) -> Vec<Arc<[i16]>> {
    call_pcms_in(&paths::sounds_dir(), call)
}

fn call_pcms_in(dir: &Path, call: Call) -> Vec<Arc<[i16]>> {
    let local = local_takes(dir, call);
    if !local.is_empty() {
        LOCAL_IN_USE.store(true, Ordering::Relaxed);
        return local;
    }
    if let Some(other) = call.stand_in() {
        return call_pcms_in(dir, other);
    }
    takes(call)
        .iter()
        .filter_map(|bytes| match decode_take(bytes) {
            Ok(pcm) => Some(pcm),
            Err(e) => {
                tracing::warn!("A {call:?} call would not decode: {e}");
                None
            }
        })
        .collect()
}

/// The rider's own takes of `call`: `calls/<call>_1.ogg` on, up to the first
/// number missing. A bad take is skipped; the others still play.
fn local_takes(dir: &Path, call: Call) -> Vec<Arc<[i16]>> {
    let name = key(call);
    let mut out = Vec::new();
    for n in 1..=MAX_LOCAL_TAKES {
        let path = dir.join("calls").join(format!("{name}_{n}.ogg"));
        if !path.exists() {
            break;
        }
        let Some(bytes) = read_local(&path) else {
            continue;
        };
        match decode_take(&bytes) {
            Ok(pcm) if LOCAL_TAKE_S.contains(&(pcm.len() as f32 / RATE as f32)) => out.push(pcm),
            Ok(pcm) => tracing::warn!(
                "Local {name} take {n} is {:.1} s, not a call: skipped",
                pcm.len() as f32 / RATE as f32
            ),
            Err(e) => tracing::warn!("Local {name} take {n} would not decode: {e}"),
        }
    }
    out
}

/// A local file's bytes, or `None` when it is missing, unreadable or too big
/// to be a sound (said, unless it is simply missing).
fn read_local(path: &Path) -> Option<Vec<u8>> {
    let len = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(_) => return None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("A local sound could not be read: {e}");
            return None;
        }
    };
    if len > MAX_LOCAL_BYTES {
        tracing::warn!("A local sound is {len} bytes, more than {MAX_LOCAL_BYTES}: skipped");
        return None;
    }
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            tracing::warn!("A local sound could not be read: {e}");
            None
        }
    }
}

/// Whether a stereo loop clicks where its last frame runs into its first:
/// the step there is bigger than all but the loop's rarest own steps.
pub fn seam_clicks(pcm: &[i16]) -> bool {
    let n = pcm.len();
    if n < CHANNELS * 2 {
        return true;
    }
    let step = |a: usize, b: usize| (pcm[a] as i32 - pcm[b] as i32).abs();
    let join = step(n - CHANNELS, 0).max(step(n - 1, 1));
    let mut steps: Vec<i32> = (CHANNELS..n)
        .step_by(CHANNELS)
        .map(|i| step(i, i - CHANNELS))
        .collect();
    steps.sort_unstable();
    let typical = steps[steps.len() * 999 / 1000];
    join > typical.max(64)
}

/// Where one sound's recording came from — `data/sounds/sources.json`.
#[derive(Debug, serde::Deserialize)]
struct Source {
    title: String,
    author: String,
    page: String,
}

/// `data/sounds/sources.json`: what every bed and call is cut from.
#[derive(Debug, serde::Deserialize)]
struct Sources {
    beds: std::collections::BTreeMap<String, Source>,
    calls: std::collections::BTreeMap<String, Source>,
}

fn sources() -> Result<Sources, serde_json::Error> {
    serde_json::from_str(include_str!("../../data/sounds/sources.json"))
}

/// The recordists of the sounds, each once, as the About dialog lists
/// people: "name url".
pub fn credits() -> Vec<String> {
    let sources = match sources() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("The sound credits would not read: {e}");
            return Vec::new();
        }
    };
    let mut out: Vec<String> = Vec::new();
    for s in sources.beds.values().chain(sources.calls.values()) {
        let line = format!("{} {}", s.author, s.page);
        if !s.title.is_empty() && !out.contains(&line) {
            out.push(line);
        }
    }
    out.sort();
    if local_in_use() {
        out.push("ElevenLabs (sounds made on this computer) https://elevenlabs.io".to_owned());
    }
    out
}

/// Why a loop could not be decoded.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("not a Vorbis stream: {0}")]
    Vorbis(#[from] lewton::VorbisError),
    #[error("{rate} Hz × {channels} channels, not {RATE} Hz × {want}")]
    Format {
        rate: u32,
        channels: u8,
        want: usize,
    },
    #[error("no sound in it")]
    Empty,
}

/// Decodes an Ogg Vorbis loop to interleaved stereo frames at [`RATE`]. The
/// bundled files are made that way; anything else is refused, not resampled.
pub fn decode(bytes: &[u8]) -> Result<Arc<[i16]>, DecodeError> {
    decode_as(bytes, CHANNELS)
}

/// Decodes an Ogg Vorbis take of a call to mono frames at [`RATE`]; anything
/// else is refused.
pub fn decode_take(bytes: &[u8]) -> Result<Arc<[i16]>, DecodeError> {
    decode_as(bytes, 1)
}

fn decode_as(bytes: &[u8], want_channels: usize) -> Result<Arc<[i16]>, DecodeError> {
    let mut reader = OggStreamReader::new(Cursor::new(bytes))?;
    let (rate, channels) = (
        reader.ident_hdr.audio_sample_rate,
        reader.ident_hdr.audio_channels,
    );
    if rate != RATE || channels as usize != want_channels {
        return Err(DecodeError::Format {
            rate,
            channels,
            want: want_channels,
        });
    }
    let mut pcm = Vec::new();
    while let Some(packet) = reader.read_dec_packet_itl()? {
        pcm.extend_from_slice(&packet);
    }
    if pcm.len() < want_channels {
        return Err(DecodeError::Empty);
    }
    Ok(pcm.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_decode_every_bundled_loop_to_a_long_stereo_loop() {
        for bed in Bed::ALL.into_iter().filter(|b| b.bundled()) {
            let pcm = decode(ogg(bed)).unwrap_or_else(|e| panic!("{bed:?}: {e}"));
            let seconds = pcm.len() as f32 / (RATE as f32 * CHANNELS as f32);
            // Long enough that its turn round is not heard as a pattern.
            assert!(seconds >= 30.0, "{bed:?} is {seconds} s long");
            assert!(seconds <= 120.0, "{bed:?} is {seconds} s long");
            assert_eq!(pcm.len() % CHANNELS, 0, "{bed:?}");
        }
    }

    #[test]
    fn should_join_every_loop_end_to_start_without_a_click() {
        // The last frame runs into the first: the step between them is no
        // bigger than the loop's own steps from one frame to the next.
        for bed in Bed::ALL.into_iter().filter(|b| b.bundled()) {
            let pcm = decode(ogg(bed)).unwrap_or_else(|e| panic!("{bed:?}: {e}"));
            assert!(!seam_clicks(&pcm), "{bed:?} clicks where it joins");
        }
    }

    #[test]
    fn should_not_open_the_bundled_loops_too_loud_or_too_quiet() {
        // The loops are levelled when they are made; one far off the others
        // would blare or vanish crossing a border.
        for bed in Bed::ALL.into_iter().filter(|b| b.bundled()) {
            let pcm = decode(ogg(bed)).unwrap_or_else(|e| panic!("{bed:?}: {e}"));
            let rms = (pcm.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / pcm.len() as f64)
                .sqrt()
                / 32_768.0;
            let db = 20.0 * rms.log10();
            assert!((-34.0..=-14.0).contains(&db), "{bed:?} at {db:.1} dBFS");
        }
    }

    #[test]
    fn should_credit_the_recording_of_every_bundled_loop() {
        let sources = sources().unwrap();
        let credits_md = include_str!("../../data/sounds/CREDITS.md");
        for bed in Bed::ALL.into_iter().filter(|b| b.bundled()) {
            let key = serde_json::to_value(bed).unwrap();
            let key = key.as_str().unwrap();
            let s = sources
                .beds
                .get(key)
                .unwrap_or_else(|| panic!("no source for {key}"));
            assert!(
                credits_md.contains(&format!("`{key}.ogg`")),
                "{key} not in CREDITS.md"
            );
            assert!(
                credits_md.contains(&s.author),
                "{} not in CREDITS.md",
                s.author
            );
            assert!(credits().contains(&format!("{} {}", s.author, s.page)));
        }
        assert_eq!(
            sources.beds.len(),
            Bed::ALL.iter().filter(|b| b.bundled()).count(),
            "a source no loop is made from"
        );
    }

    #[test]
    fn should_credit_every_call_and_bundle_every_take_it_lists() {
        let sources = sources().unwrap();
        let credits_md = include_str!("../../data/sounds/CREDITS.md");
        for call in Call::ALL.into_iter().filter(|c| c.bundled()) {
            let key = serde_json::to_value(call).unwrap();
            let key = key.as_str().unwrap();
            let s = sources
                .calls
                .get(key)
                .unwrap_or_else(|| panic!("no source for {key}"));
            // The takes made are the takes bundled: one added to the list but
            // not to `takes`, or the other way, would ship unheard or fail.
            let listed: serde_json::Value =
                serde_json::from_str(include_str!("../../data/sounds/sources.json")).unwrap();
            let listed = listed["calls"][key]["takes"].as_array().map_or(0, Vec::len);
            assert_eq!(listed, takes(call).len(), "{key}");
            assert!(
                credits_md.contains(&format!("`calls/{key}_*.ogg`")),
                "{key} not in CREDITS.md"
            );
            assert!(credits().contains(&format!("{} {}", s.author, s.page)));
        }
        let bundled = Call::ALL.iter().filter(|c| c.bundled()).count();
        assert_eq!(sources.calls.len(), bundled, "a call no one makes");
    }

    #[test]
    fn should_decode_every_take_of_every_call_to_a_short_mono_call() {
        for call in Call::ALL {
            for (n, bytes) in takes(call).iter().enumerate() {
                let pcm = decode_take(bytes).unwrap_or_else(|e| panic!("{call:?} {n}: {e}"));
                let seconds = pcm.len() as f32 / RATE as f32;
                assert!((0.3..=6.0).contains(&seconds), "{call:?} {n}: {seconds} s");
                // It starts and ends in silence, so it never clicks in or out.
                let edge = |i: usize| (pcm[i] as i32).abs();
                assert!(edge(0) < 64 && edge(pcm.len() - 1) < 64, "{call:?} {n}");
                // And a loop is no take: the stereo beds are refused here.
                assert!(decode(bytes).is_err());
            }
        }
        assert!(decode_take(ogg(Bed::Wind)).is_err());
    }

    // ── The rider's own sounds ──────────────────────────────────────────

    use crate::data::paths::testing::ScratchDir;

    fn bundled(bed: Bed) -> Arc<[i16]> {
        decode(ogg(bed)).unwrap()
    }

    fn put(dir: &Path, name: &str, bytes: &[u8]) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn should_play_the_bundled_loop_when_there_is_no_sounds_folder() {
        let dir = ScratchDir::new("sounds");
        let missing = dir.join("not-there");
        assert_eq!(
            bed_pcm_in(&missing, Bed::Cicadas).unwrap(),
            bundled(Bed::Cicadas)
        );
    }

    #[test]
    fn should_play_the_local_loop_in_place_of_the_bundled_one() {
        let dir = ScratchDir::new("sounds");
        // The wind file, laid down as the cicadas: what plays is the wind.
        put(&dir, "cicadas.ogg", ogg(Bed::Wind));
        assert_eq!(bed_pcm_in(&dir, Bed::Cicadas).unwrap(), bundled(Bed::Wind));
        // The other beds are untouched.
        assert_eq!(bed_pcm_in(&dir, Bed::Alpine).unwrap(), bundled(Bed::Alpine));
    }

    #[test]
    fn should_fall_back_to_the_bundled_loop_when_the_local_one_is_bad() {
        let wind = ogg(Bed::Wind);
        let bad: [(&str, Vec<u8>); 4] = [
            (
                "not vorbis",
                b"OggS but not really a stream at all".to_vec(),
            ),
            ("empty", Vec::new()),
            // A twentieth of a 36 s loop is under the 10 s a loop needs.
            ("truncated", wind[..wind.len() / 20].to_vec()),
            // A mono take is no loop.
            ("mono", takes(Call::Gull)[0].to_vec()),
        ];
        for (why, bytes) in bad {
            let dir = ScratchDir::new("sounds");
            put(&dir, "cicadas.ogg", &bytes);
            let pcm = bed_pcm_in(&dir, Bed::Cicadas).unwrap();
            assert_eq!(pcm, bundled(Bed::Cicadas), "{why}");
        }
    }

    #[test]
    fn should_refuse_a_local_sound_one_byte_over_the_limit_unread() {
        let dir = ScratchDir::new("sounds");
        let over = dir.join("too-big.ogg");
        let file = std::fs::File::create(&over).unwrap();
        file.set_len(MAX_LOCAL_BYTES + 1).unwrap();
        assert!(read_local(&over).is_none());
        let at = dir.join("at-limit.ogg");
        let file = std::fs::File::create(&at).unwrap();
        file.set_len(MAX_LOCAL_BYTES).unwrap();
        assert_eq!(
            read_local(&at).map(|b| b.len() as u64),
            Some(MAX_LOCAL_BYTES)
        );
    }

    #[test]
    fn should_hear_a_click_in_a_loop_that_jumps_where_it_joins() {
        // A smooth ramp up and down joins cleanly; cut it at the top and the
        // join jumps from loud to silent.
        let frames: Vec<i16> = (0..48_000)
            .map(|i| ((i as f32 / 48_000.0 * std::f32::consts::TAU).sin() * 8_000.0) as i16)
            .flat_map(|s| [s, s])
            .collect();
        assert!(!seam_clicks(&frames));
        let cut = &frames[..frames.len() / 4];
        assert!(seam_clicks(cut));
        assert!(seam_clicks(&[]));
    }

    #[test]
    fn should_play_the_bundled_takes_when_there_are_no_local_ones() {
        let dir = ScratchDir::new("sounds");
        assert_eq!(
            call_pcms_in(&dir, Call::Goat).len(),
            takes(Call::Goat).len()
        );
    }

    #[test]
    fn should_play_the_stand_in_for_a_passing_animal_without_takes() {
        let dir = ScratchDir::new("sounds");
        let goat = call_pcms_in(&dir, Call::Goat);
        assert_eq!(call_pcms_in(&dir, Call::GoatBells), goat);
        assert!(call_pcms_in(&dir, Call::Dogs).is_empty());
        put(&dir, "calls/goat_bells_1.ogg", takes(Call::Gull)[0]);
        assert_eq!(call_pcms_in(&dir, Call::GoatBells).len(), 1);
    }

    #[test]
    fn should_play_only_the_local_takes_when_there_are_some() {
        let dir = ScratchDir::new("sounds");
        put(&dir, "calls/goat_1.ogg", takes(Call::Gull)[0]);
        put(&dir, "calls/goat_2.ogg", takes(Call::Gull)[1]);
        let pcms = call_pcms_in(&dir, Call::Goat);
        assert_eq!(pcms.len(), 2);
        assert_eq!(pcms[0], decode_take(takes(Call::Gull)[0]).unwrap());
        assert_eq!(pcms[1], decode_take(takes(Call::Gull)[1]).unwrap());
    }

    #[test]
    fn should_stop_at_the_first_missing_take_number() {
        let dir = ScratchDir::new("sounds");
        put(&dir, "calls/goat_1.ogg", takes(Call::Gull)[0]);
        put(&dir, "calls/goat_3.ogg", takes(Call::Gull)[1]);
        assert_eq!(call_pcms_in(&dir, Call::Goat).len(), 1);
    }

    #[test]
    fn should_skip_a_bad_local_take_and_keep_the_others() {
        let dir = ScratchDir::new("sounds");
        put(&dir, "calls/goat_1.ogg", takes(Call::Gull)[0]);
        put(&dir, "calls/goat_2.ogg", b"not a sound");
        put(&dir, "calls/goat_3.ogg", ogg(Bed::Wind)); // a stereo loop, no take
        put(&dir, "calls/goat_4.ogg", takes(Call::Gull)[1]);
        assert_eq!(call_pcms_in(&dir, Call::Goat).len(), 2);
    }

    #[test]
    fn should_fall_back_to_the_bundled_takes_when_every_local_one_is_bad() {
        let dir = ScratchDir::new("sounds");
        put(&dir, "calls/goat_1.ogg", b"not a sound");
        assert_eq!(
            call_pcms_in(&dir, Call::Goat).len(),
            takes(Call::Goat).len()
        );
    }

    /// Runs a folder of the rider's own sounds through the checks the app
    /// makes, and says which would play:
    /// `CYCLE_CHECK_SOUNDS=<sounds-dir> cargo test -- --ignored --nocapture check_local_sounds`
    #[test]
    #[ignore]
    fn check_local_sounds() {
        let Some(dir) = std::env::var_os("CYCLE_CHECK_SOUNDS") else {
            panic!("set CYCLE_CHECK_SOUNDS to a sounds folder");
        };
        let dir = std::path::PathBuf::from(dir);
        for bed in Bed::ALL {
            let local = local_bed(&dir, bed).is_some();
            println!(
                "bed  {:<10} {}",
                key(bed),
                if local { "LOCAL" } else { "bundled" }
            );
        }
        for call in Call::ALL {
            let n = local_takes(&dir, call).len();
            println!(
                "call {:<10} {}",
                key(call),
                if n > 0 {
                    format!("LOCAL ×{n}")
                } else {
                    "bundled".into()
                }
            );
        }
    }

    /// Not a test: renders a minute of each biome, day and night, through the real
    /// [`Caller`](crate::data::ambience::Caller) and [`Mixer`](crate::audio::mix::Mixer) at
    /// the default volume, as a ride in the middle of that biome would sound. The
    /// sounds come from `CYCLE_CHECK_SOUNDS` (falling back to the bundled ones as the
    /// app does) and the WAVs go to `CYCLE_RENDER_TO`:
    ///
    /// `CYCLE_CHECK_SOUNDS=<sounds-dir> CYCLE_RENDER_TO=<dir> cargo test -- --ignored
    /// --nocapture render_biome_mixes`; `CYCLE_RENDER_DENSITY=3` brings the calls three
    /// times as often.
    #[test]
    #[ignore]
    fn render_biome_mixes() {
        use crate::audio::mix::Mixer;
        use crate::data::ambience::{gains, playable, Caller};
        use crate::data::biome::{Biome, COUNT};

        let (Some(dir), Some(to)) = (
            std::env::var_os("CYCLE_CHECK_SOUNDS"),
            std::env::var_os("CYCLE_RENDER_TO"),
        ) else {
            panic!("set CYCLE_CHECK_SOUNDS and CYCLE_RENDER_TO");
        };
        let (dir, to) = (std::path::PathBuf::from(dir), std::path::PathBuf::from(to));
        std::fs::create_dir_all(&to).unwrap();
        let local = local_beds_in(&dir);
        let takes: Vec<Vec<Arc<[i16]>>> =
            Call::ALL.iter().map(|&c| call_pcms_in(&dir, c)).collect();
        // As the settings' default volume, and as `hear()` ticks.
        const VOLUME: f32 = 0.7;
        const TICK_S: f32 = 0.25;
        const WARM_S: f32 = 6.0;
        const LENGTH_S: f32 = 60.0;
        // Calls this many times as often as on a ride, at the same loudness, so a
        // minute holds more of them.
        let density: f32 = std::env::var("CYCLE_RENDER_DENSITY")
            .ok()
            .and_then(|d| d.parse().ok())
            .unwrap_or(1.0);
        for (i, biome) in Biome::ALL.into_iter().enumerate() {
            for night in [false, true] {
                let mut land = [0.0f32; COUNT];
                land[biome as usize] = 1.0;
                let mut mixer = Mixer::new();
                let target = playable(&gains(&land, night), &local);
                mixer.set_targets(&target);
                mixer.set_master(VOLUME);
                for bed in mixer.wanted() {
                    mixer.install(bed, bed_pcm_in(&dir, bed).unwrap());
                }
                let mut caller = Caller::new(0x5eed + i as u64 * 2 + night as u64);
                let block = (TICK_S * RATE as f32) as usize * CHANNELS;
                let mut out = vec![0.0f32; block];
                let mut pcm: Vec<i16> = Vec::new();
                let ticks = ((WARM_S + LENGTH_S) / TICK_S) as usize;
                let mut cries = 0;
                for t in 0..ticks {
                    for cry in caller.tick(TICK_S * density, &land, night) {
                        let all = &takes[cry.call as usize];
                        if all.is_empty() {
                            continue;
                        }
                        let take = Arc::clone(&all[cry.take as usize % all.len()]);
                        mixer.shoot(take, cry.gain, cry.pan);
                        cries += 1;
                    }
                    mixer.fill(&mut out);
                    // The warm-up lets the bed fade in, as it has by the time a ride is
                    // under way.
                    if t as f32 * TICK_S >= WARM_S {
                        pcm.extend(out.iter().map(|&s| (s * 32_767.0) as i16));
                    }
                }
                let name = format!(
                    "{}-{:?}-{}.wav",
                    i + 1,
                    biome,
                    if night { "night" } else { "day" }
                )
                .to_lowercase();
                write_wav(&to.join(&name), &pcm);
                println!("{name}: {cries} calls");
            }
        }
    }

    /// Not a test: renders the rider passing each encounter at 29 km/h over its
    /// biome's bed, and the wind of riding from 10 to 55 km/h and back, for the rider
    /// to listen to. Set up as `render_biome_mixes`; `CYCLE_RENDER_DOPPLER=3` makes the
    /// Doppler shift three times the real one.
    #[test]
    #[ignore]
    fn render_passings() {
        use crate::audio::mix::Mixer;
        use crate::data::ambience::{gains, playable, with_ride_wind};
        use crate::data::biome::{Biome, COUNT};
        use crate::data::course3d::RoadPoint;
        use crate::data::encounters::{Director, Kind, Trigger};
        use crate::data::passing::{Ear, Listener, DOPPLER_SCALE};

        let (Some(dir), Some(to)) = (
            std::env::var_os("CYCLE_CHECK_SOUNDS"),
            std::env::var_os("CYCLE_RENDER_TO"),
        ) else {
            panic!("set CYCLE_CHECK_SOUNDS and CYCLE_RENDER_TO");
        };
        let (dir, to) = (std::path::PathBuf::from(dir), std::path::PathBuf::from(to));
        std::fs::create_dir_all(&to).unwrap();
        let doppler: f32 = std::env::var("CYCLE_RENDER_DOPPLER")
            .ok()
            .and_then(|d| d.parse().ok())
            .unwrap_or(DOPPLER_SCALE);
        const TICK_S: f32 = 0.05;
        const AT_M: f32 = 500.0;
        let local = local_beds_in(&dir);
        let road: Vec<RoadPoint> = (0..150)
            .map(|i| RoadPoint {
                pos: [0.0, 0.0, -10.0 * i as f32],
                distance_m: 10.0 * i as f32,
            })
            .collect();
        // Renders `secs` of `biome` with the speed `speed(t)`, `trigger` on the road.
        let render = |biome: Biome, secs: f32, from_m: f32, speed: &dyn Fn(f32) -> f32, trigger| {
            let mut land = [0.0f32; COUNT];
            land[biome as usize] = 1.0;
            let mut mixer = Mixer::new();
            mixer.set_master(0.7);
            let mut director = Director::new(Vec::from_iter(trigger));
            let mut ear = Ear::new(doppler);
            let (mut rider, mut last, mut plays) = (from_m, None, 0);
            let mut out = vec![0.0f32; (TICK_S * RATE as f32) as usize * CHANNELS];
            let mut pcm: Vec<i16> = Vec::new();
            for k in 0..(secs / TICK_S) as i64 {
                let t = k as f32 * TICK_S;
                let v = speed(t);
                let bed = with_ride_wind(&gains(&land, false), v);
                mixer.set_targets(&playable(&bed, &local));
                for bed in mixer.wanted() {
                    mixer.install(bed, bed_pcm_in(&dir, bed).unwrap());
                }
                director.update(&road, rider, v, t);
                if let Some(s) = director.sounding() {
                    let me = Listener {
                        pos: [0.0, 0.0, -rider],
                        yaw: -std::f32::consts::FRAC_PI_2,
                    };
                    let h = ear.listen(s.encounter, s.pos, s.voice.near_m, &me, k * 50_000);
                    if let Some(id) = s.play {
                        if s.play != last {
                            last = s.play;
                            plays += 1;
                            let takes = call_pcms_in(&dir, s.voice.call);
                            if !takes.is_empty() {
                                let take = Arc::clone(&takes[s.take as usize % takes.len()]);
                                mixer.pass(id, take, &h);
                            }
                        }
                        mixer.steer(id, &h);
                    }
                }
                mixer.fill(&mut out);
                pcm.extend(out.iter().map(|&s| (s * 32_767.0) as i16));
                rider += v * TICK_S;
            }
            (pcm, plays)
        };
        let render_kind = |kind: Kind| {
            let biome = Biome::ALL
                .into_iter()
                .find(|&b| Kind::choices(b).contains(&kind))
                .unwrap();
            let trigger = Trigger {
                at_m: AT_M,
                kind,
                side: 1.0,
                seed: 5,
            };
            let (pcm, plays) = render(biome, 30.0, AT_M - 150.0, &|_| 8.0, Some(trigger));
            let name = format!("{kind:?}.wav").to_lowercase();
            write_wav(&to.join(&name), &pcm);
            println!("{name}: {plays} sounds");
        };
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    while let Some(&kind) = Kind::ALL.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if kind.voice().is_some() {
                            render_kind(kind);
                        }
                    }
                });
            }
        });
        let speed = |t: f32| (10.0 + 45.0 * (t / 50.0 * std::f32::consts::PI).sin()) / 3.6;
        let (pcm, _) = render(Biome::Temperate, 50.0, 0.0, &speed, None);
        write_wav(&to.join("ride-wind.wav"), &pcm);
    }

    /// 16-bit stereo PCM at the mix rate, as a WAV file.
    fn write_wav(path: &Path, pcm: &[i16]) {
        let data = (pcm.len() * 2) as u32;
        let mut b = Vec::with_capacity(44 + data as usize);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&(CHANNELS as u16).to_le_bytes());
        b.extend_from_slice(&RATE.to_le_bytes());
        b.extend_from_slice(&(RATE * CHANNELS as u32 * 2).to_le_bytes());
        b.extend_from_slice(&((CHANNELS * 2) as u16).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        for s in pcm {
            b.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn should_bundle_takes_of_exactly_the_calls_said_to_be_bundled() {
        for call in Call::ALL {
            assert_eq!(!takes(call).is_empty(), call.bundled(), "{call:?}");
        }
    }

    #[test]
    fn should_keep_a_local_only_call_silent_without_local_takes() {
        let dir = ScratchDir::new("sounds");
        assert!(call_pcms_in(&dir, Call::Cow).is_empty());
        put(&dir, "calls/cow_1.ogg", takes(Call::Goat)[0]);
        assert_eq!(call_pcms_in(&dir, Call::Cow).len(), 1);
    }

    #[test]
    fn should_play_a_local_only_bed_as_its_fallback_without_a_local_file() {
        let dir = ScratchDir::new("sounds");
        assert_eq!(bed_pcm_in(&dir, Bed::Meadow).unwrap(), bundled(Bed::Wind));
        put(&dir, "meadow.ogg", ogg(Bed::Alpine));
        assert_eq!(bed_pcm_in(&dir, Bed::Meadow).unwrap(), bundled(Bed::Alpine));
    }

    #[test]
    fn should_say_which_beds_the_rider_has_without_decoding_them() {
        let dir = ScratchDir::new("sounds");
        assert_eq!(local_beds_in(&dir), [false; BED_COUNT]);
        put(&dir, "reeds.ogg", ogg(Bed::Wind));
        put(&dir, "crickets.ogg", b""); // empty: no sound
        let local = local_beds_in(&dir);
        assert!(local[Bed::Reeds as usize]);
        assert!(!local[Bed::Crickets as usize]);
        assert_eq!(local.iter().filter(|&&l| l).count(), 1);
    }

    #[test]
    fn should_name_local_files_as_biomes_json_names_the_sounds() {
        assert_eq!(key(Bed::Cicadas), "cicadas");
        assert_eq!(key(Call::Songbird), "songbird");
    }

    #[test]
    fn should_refuse_what_is_not_vorbis() {
        assert!(decode(b"").is_err());
        assert!(decode(b"OggS but not really a stream at all").is_err());
        assert!(decode(&[0u8; 4096]).is_err());
    }

    #[test]
    fn should_refuse_a_truncated_loop_without_panicking() {
        for bed in Bed::ALL.into_iter().filter(|b| b.bundled()) {
            let whole = ogg(bed);
            for cut in [
                0,
                10,
                100,
                1_000,
                whole.len() / 3,
                whole.len().saturating_sub(1),
            ] {
                // Either refused or decoded short — never a panic.
                let _ = decode(&whole[..cut.min(whole.len())]);
            }
        }
    }
}
