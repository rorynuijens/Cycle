//! The app's one ambient player: a stream to the sound server, opened the
//! first time a ride is heard and left resting — corked — while it is
//! silent, so an idle app keeps no sound card awake.
//!
//! Called from the GTK main thread; the connection, the decoding and the
//! mixing all happen on the tokio runtime and the sound server's thread.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use pulseaudio::{protocol, AsPlaybackSource, Client};

use super::beds;
use super::mix::{Mixer, CHANNELS, RATE};
use crate::data::ambience::{self, Call, Cry, Gains, BED_COUNT, CALL_COUNT};
use crate::data::passing::Hearing;

/// How much sound the server keeps queued: short, so a fade asked for is
/// heard at once, long enough that a busy moment does not break it up.
const QUEUED_S: f32 = 0.25;
/// How often the player looks whether the mix has gone quiet or woken.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Silent this long, the stream is corked.
const CORK_AFTER: Duration = Duration::from_secs(10);
/// A loop silent this long is let go, whatever else is playing: the rider's
/// own take 5 MB each. It is decoded again when next wanted.
const FORGET_AFTER: Duration = Duration::from_secs(60);
/// Silent this long with no one to play for, the connection is closed.
const CLOSE_AFTER: Duration = Duration::from_secs(300);
/// After a failed connection, the next try waits this long.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// How long a sound server's cookie is, in bytes.
const COOKIE_LEN: usize = 256;

/// The cookie to log in with: the one read, or all zeros without a good one.
///
/// `Client::from_env` sends an empty cookie when it finds no file, and
/// PipeWire refuses any but a full-length one. The Flatpak sandbox has no
/// cookie file, so that silenced every Flatpak install while builds outside
/// the sandbox played. PipeWire does not check what the cookie holds, and
/// zeros are what libpulse itself sends without one.
fn cookie_to_send(read: Option<Vec<u8>>) -> Vec<u8> {
    read.filter(|c| c.len() == COOKIE_LEN)
        .unwrap_or_else(|| vec![0; COOKIE_LEN])
}

/// Connects to the sound server the environment names.
fn connect() -> Result<Client, pulseaudio::ClientError> {
    let path =
        pulseaudio::socket_path_from_env().ok_or(pulseaudio::ClientError::ServerUnavailable)?;
    let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok());
    let socket = std::os::unix::net::UnixStream::connect(path)?;
    Client::new_unix(c"Tour du Salon", socket, Some(cookie_to_send(cookie)))
}

/// Who is asking for sound — each 3D view has its own, so one closing does
/// not silence another that took over.
pub type Owner = u64;

/// A new owner, never handed out before.
pub fn next_owner() -> Owner {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct Ambience {
    mixer: Arc<Mutex<Mixer>>,
    control: Mutex<Control>,
    rt: tokio::runtime::Handle,
}

/// A call's takes, decoded: mono frames each.
type Takes = Arc<[Arc<[i16]>]>;

struct Control {
    owner: Option<Owner>,
    volume: f32,
    /// Whether the connection task is up.
    running: bool,
    /// The beds being decoded right now.
    loading: [bool; BED_COUNT],
    /// The beds that would not decode: not tried again.
    broken: [bool; BED_COUNT],
    /// Every call's takes, once decoded — kept for the app's life: a few
    /// seconds each, and the mix never frees one on the server's thread.
    takes: [Option<Takes>; CALL_COUNT],
    /// The calls being decoded right now.
    takes_loading: [bool; CALL_COUNT],
    /// Which beds the rider has a sound of their own for: read once, off
    /// the main thread, at [`init`]. Until then, none.
    local_beds: [bool; BED_COUNT],
}

// By hand: `Default` stops at arrays of 32, and there are more calls.
impl Default for Control {
    fn default() -> Self {
        Self {
            owner: None,
            volume: 0.0,
            running: false,
            loading: [false; BED_COUNT],
            broken: [false; BED_COUNT],
            takes: std::array::from_fn(|_| None),
            takes_loading: [false; CALL_COUNT],
            local_beds: [false; BED_COUNT],
        }
    }
}

static AMBIENCE: OnceLock<Ambience> = OnceLock::new();

/// Sets up the player at `volume` (0 to 1, 0 for off). Nothing connects
/// until something is played.
pub fn init(rt: tokio::runtime::Handle, volume: f32) {
    let player = AMBIENCE.get_or_init(|| Ambience {
        mixer: Arc::new(Mutex::new(Mixer::new())),
        control: Mutex::new(Control::default()),
        rt,
    });
    player.set_volume(volume);
    player.rt.spawn(async move {
        if let Ok(local) = tokio::task::spawn_blocking(beds::local_beds).await {
            lock(&player.control).local_beds = local;
        }
    });
}

/// The player, once [`init`] has run.
pub fn get() -> Option<&'static Ambience> {
    AMBIENCE.get()
}

/// A lock that a panic elsewhere does not poison: the mix is plain numbers,
/// fit to carry on with whatever it held.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Ambience {
    /// How loud the ambience plays, from 0 (off) to 1.
    pub fn set_volume(&'static self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let owned = {
            let mut c = lock(&self.control);
            c.volume = volume;
            c.owner.is_some()
        };
        if owned {
            lock(&self.mixer).set_master(volume);
            self.wake();
        }
    }

    /// `owner` is showing a ride whose land sounds as `gains` says. Called
    /// a few times a second while it is on screen.
    pub fn play(&'static self, owner: Owner, gains: &Gains) {
        let (volume, local) = {
            let mut c = lock(&self.control);
            c.owner = Some(owner);
            (c.volume, c.local_beds)
        };
        {
            let mut m = lock(&self.mixer);
            m.set_targets(&ambience::playable(gains, &local));
            m.set_master(volume);
        }
        if volume > 0.0 {
            self.wake();
        }
    }

    /// `owner` hears `cry` now — or, the first time its call is asked for,
    /// as soon as its takes are decoded.
    pub fn cry(&'static self, owner: Owner, cry: &Cry) {
        let cry = *cry;
        self.with_take(owner, cry.call, cry.take, move |mixer, take| {
            mixer.shoot(take, cry.gain, cry.pan);
        });
    }

    /// `owner` hears a passing animal make `call`, as sound `id`: `h` until
    /// [`Self::steer`] moves it.
    pub fn pass(&'static self, owner: Owner, id: u32, call: Call, take: u32, h: Hearing) {
        self.with_take(owner, call, take, move |mixer, take| {
            mixer.pass(id, take, &h);
        });
    }

    /// Passing sound `id` is now heard as `h`.
    pub fn steer(&self, owner: Owner, id: u32, h: &Hearing) {
        if lock(&self.control).owner == Some(owner) {
            lock(&self.mixer).steer(id, h);
        }
    }

    /// Hands `play` one of `call`'s takes, if `owner` is the one heard: at
    /// once, or when they are decoded, off the main thread, the first time.
    /// Asked again while they are being decoded, it is left out.
    fn with_take(
        &'static self,
        owner: Owner,
        call: Call,
        take: u32,
        play: impl FnOnce(&mut Mixer, Arc<[i16]>) + Send + 'static,
    ) {
        let i = call as usize;
        let mut c = lock(&self.control);
        if c.owner != Some(owner) || c.volume == 0.0 {
            return;
        }
        if let Some(takes) = c.takes[i].clone() {
            drop(c);
            self.play_take(&takes, take, play);
            return;
        }
        if c.takes_loading[i] {
            return;
        }
        c.takes_loading[i] = true;
        drop(c);
        self.rt.spawn(async move {
            let decoded = tokio::task::spawn_blocking(move || beds::call_pcms(call))
                .await
                .unwrap_or_default();
            let takes: Takes = decoded.into();
            let still_heard = {
                let mut c = lock(&self.control);
                c.takes_loading[i] = false;
                c.takes[i] = Some(Arc::clone(&takes));
                c.owner == Some(owner) && c.volume > 0.0
            };
            if still_heard {
                self.play_take(&takes, take, play);
            }
        });
    }

    fn play_take(
        &'static self,
        takes: &Takes,
        take: u32,
        play: impl FnOnce(&mut Mixer, Arc<[i16]>),
    ) {
        if takes.is_empty() {
            return;
        }
        let pcm = Arc::clone(&takes[take as usize % takes.len()]);
        play(&mut lock(&self.mixer), pcm);
        self.wake();
    }

    /// `owner` is gone from the screen: its sound fades out, unless another
    /// has taken over since.
    pub fn release(&self, owner: Owner) {
        let mut c = lock(&self.control);
        if c.owner == Some(owner) {
            c.owner = None;
            lock(&self.mixer).set_master(0.0);
        }
    }

    /// Decodes the loops now wanted and makes sure the stream is up.
    fn wake(&'static self) {
        let wanted = lock(&self.mixer).wanted();
        let mut c = lock(&self.control);
        for bed in wanted {
            let i = bed as usize;
            if c.loading[i] || c.broken[i] {
                continue;
            }
            c.loading[i] = true;
            self.rt.spawn(async move {
                let decoded = tokio::task::spawn_blocking(move || beds::bed_pcm(bed))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                let mut c = lock(&self.control);
                c.loading[i] = false;
                match decoded {
                    Ok(pcm) => lock(&self.mixer).install(bed, pcm),
                    Err(e) => {
                        c.broken[i] = true;
                        tracing::warn!("The {bed:?} ambience would not decode: {e}");
                    }
                }
            });
        }
        if !c.running {
            c.running = true;
            self.rt.spawn(self.run());
        }
    }

    /// Keeps a stream to the sound server while there is sound to play.
    async fn run(&'static self) {
        loop {
            match self.stream_while_wanted().await {
                Ok(()) => {
                    lock(&self.control).running = false;
                    return;
                }
                Err(e) => {
                    // Once per failure, not per frame: no sound server in a
                    // sandbox without the socket, or one that went away.
                    tracing::warn!("No ambient sound: {e}");
                    tokio::time::sleep(RETRY_AFTER).await;
                    let c = lock(&self.control);
                    if c.owner.is_none() || c.volume == 0.0 {
                        drop(c);
                        lock(&self.control).running = false;
                        return;
                    }
                }
            }
        }
    }

    /// Streams the mix until it has been silent with no one to play for
    /// long enough to close; errs when the server cannot be reached or the
    /// connection breaks.
    async fn stream_while_wanted(&'static self) -> Result<(), pulseaudio::ClientError> {
        let client = tokio::task::spawn_blocking(connect)
            .await
            .map_err(|e| pulseaudio::ClientError::Io(std::io::Error::other(e)))??;
        let mut props = protocol::Props::new();
        props.set(protocol::Prop::MediaName, c"Ambient sound");
        props.set(protocol::Prop::MediaRole, c"game");
        props.set(
            protocol::Prop::ApplicationIconName,
            c"io.github.rorynuijens.Cycle",
        );
        let frame_bytes = (CHANNELS * std::mem::size_of::<f32>()) as u32;
        let params = protocol::PlaybackStreamParams {
            sample_spec: protocol::SampleSpec {
                format: protocol::SampleFormat::Float32Le,
                channels: CHANNELS as u8,
                sample_rate: RATE,
            },
            channel_map: protocol::ChannelMap::stereo(),
            cvolume: Some(protocol::ChannelVolume::norm(CHANNELS as u8)),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: protocol::stream::BufferAttr {
                target_length: (QUEUED_S * RATE as f32) as u32 * frame_bytes,
                ..Default::default()
            },
            flags: protocol::stream::StreamFlags {
                adjust_latency: true,
                ..Default::default()
            },
            props,
            ..Default::default()
        };
        let mixer = Arc::clone(&self.mixer);
        let mut scratch: Vec<f32> = Vec::new();
        let fill = move |buf: &mut [u8]| {
            let frames = buf.len() / frame_bytes as usize;
            if frames == 0 {
                buf.fill(0);
                return buf.len();
            }
            scratch.resize(frames * CHANNELS, 0.0);
            lock(&mixer).fill(&mut scratch);
            for (bytes, s) in buf.as_chunks_mut::<4>().0.iter_mut().zip(&scratch) {
                bytes.copy_from_slice(&s.to_le_bytes());
            }
            frames * frame_bytes as usize
        };
        let stream = client
            .create_playback_stream(params, fill.as_playback_source())
            .await?;
        tracing::info!("Ambient sound stream open");

        let mut corked = false;
        let mut quiet_for = Duration::ZERO;
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let (resting, freed) = {
                let mut m = lock(&self.mixer);
                (m.is_resting(), m.forget_silent(LOOK_EVERY, FORGET_AFTER))
            };
            // Dropped here, off the sound server's thread.
            drop(freed);
            quiet_for = if resting {
                quiet_for + LOOK_EVERY
            } else {
                Duration::ZERO
            };
            if resting && !corked && quiet_for >= CORK_AFTER {
                stream.cork().await?;
                let heard = lock(&self.mixer).heard_frames();
                tracing::debug!("Ambient sound stream resting, {heard} frames heard so far");
                corked = true;
            } else if !resting && corked {
                stream.uncork().await?;
                tracing::debug!("Ambient sound stream woken");
                corked = false;
            } else if !corked {
                // Asks the server something now and then, so a connection
                // that broke is noticed and opened again.
                stream.timing_info().await?;
            }
            if corked && quiet_for >= CLOSE_AFTER && lock(&self.control).owner.is_none() {
                stream.delete().await?;
                tracing::info!("Ambient sound stream closed");
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::ambience::Bed;

    #[test]
    fn should_send_zeros_of_the_full_length_when_there_is_no_cookie_file() {
        // What the Flatpak sandbox gets: PipeWire refuses an empty cookie.
        assert_eq!(cookie_to_send(None), vec![0; 256]);
    }

    #[test]
    fn should_send_zeros_rather_than_a_cookie_of_the_wrong_length() {
        for len in [0, 1, 255, 257] {
            assert_eq!(cookie_to_send(Some(vec![7; len])), vec![0; 256], "{len}");
        }
    }

    #[test]
    fn should_send_a_full_length_cookie_as_it_was_read() {
        assert_eq!(cookie_to_send(Some(vec![7; 256])), vec![7; 256]);
    }

    /// Plays, falls quiet long enough for the stream to cork, and plays
    /// again — against the real sound server, at a volume nobody hears.
    /// Needs one: `cargo test -- --ignored should_play_again_after_resting`.
    /// Run it with `HOME` at an empty directory too: that is how the Flatpak
    /// sandbox connects, with no cookie file.
    #[test]
    #[ignore]
    fn should_play_again_after_resting() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let player: &'static Ambience = Box::leak(Box::new(Ambience {
            mixer: Arc::new(Mutex::new(Mixer::new())),
            control: Mutex::new(Control::default()),
            rt: rt.handle().clone(),
        }));
        player.set_volume(0.001);
        let mut gains = [0.0; BED_COUNT];
        gains[Bed::Wind as usize] = 1.0;
        let heard = || lock(&player.mixer).heard_frames();
        let ride = |label: &str| {
            let before = heard();
            for _ in 0..12 {
                player.play(7, &gains);
                std::thread::sleep(Duration::from_millis(250));
            }
            let after = heard();
            eprintln!("{label}: {} frames heard", after - before);
            assert!(after - before > RATE as u64, "{label}: nothing heard");
        };
        ride("first ride");
        // A call is decoded on its first asking, and heard once it is.
        let gull = Cry {
            call: Call::Gull,
            take: 3,
            gain: 1.0,
            pan: 0.5,
        };
        player.cry(7, &gull);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(lock(&player.mixer).calls_playing(), 1);
        player.release(7);
        std::thread::sleep(CORK_AFTER + Duration::from_secs(3));
        ride("second ride");
    }
}
