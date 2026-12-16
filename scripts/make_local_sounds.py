#!/usr/bin/env python3
"""Turn a generated sound into one of the rider's own sounds.

The app plays a sound from its data folder in place of the bundled recording
when one is there (src/audio/beds.rs, `data::paths::sounds_dir`). Those sounds
are generated with ElevenLabs, whose terms forbid handing the files on, so they
are made on the rider's machine and NEVER committed: see
docs/decisions/audio.md.

A bed is folded into a seamless loop (its last seconds cross-faded into its
first), softened, made quiet and written as <sounds>/<bed>.ogg, 48 kHz
stereo Vorbis. A call take is faded in and out, made quiet
and written as <sounds>/calls/<call>_<n>.ogg, 48 kHz mono Vorbis.

    python3 -I scripts/make_local_sounds.py bed  <bed>  <in-file> <sounds-dir> [trim-db]
    python3 -I scripts/make_local_sounds.py call <call> <n> <in-file> <sounds-dir>

<sounds-dir> is the `sounds` folder inside the app's data folder, e.g. for the
installed Flatpak ~/.var/app/io.github.rorynuijens.Cycle/data/cycle/sounds.
[trim-db] lowers a bed below the others: -5 for the insects (cicadas, crickets), -3 for
the frogs and the alpine wind.
Needs ffmpeg with libvorbis.
"""

import array
import os
import re
import subprocess
import sys

# -I leaves this script's folder off the path; the shared steps live beside it.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import make_ambience as m  # noqa: E402

# The trim a generated loop folds over: as the bundled beds.
CROSS_S = m.CROSS_S
# The shortest loop the app takes (MIN_LOCAL_LOOP_S in beds.rs), plus the fold.
MIN_BED_S = 10.0 + CROSS_S
# The sounds are there to relax the rider: a bed is felt more than listened to. How
# loud one is, as the ear hears it (the bundled wind measures -24.8). Not an RMS level:
# leaves at the same RMS as a low wind sound up to 7 LU louder.
BED_LUFS = -33.0
# A bed is softened first. Hiss tires the ear, so the highs roll off gently from here...
SOFT_HZ = 1500
# ...and slow compression evens out the gusts, which otherwise swell and nag. The
# threshold is set against this working level.
WORK_LUFS = -25.0
SOFTEN = f"highpass=f=80,lowpass=f={SOFT_HZ}:p=1,lowpass=f={SOFT_HZ}:p=1"
EVEN = "acompressor=threshold=-34dB:ratio=3:attack=400:release=2000:detection=rms"
# The loudest moment of a call, and where its highs roll off: further away, and
# never a surprise.
CALL_PEAK_LUFS = -20.0
CALL_SOFT = "lowpass=f=4000:p=1"


def length_s(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path],
        check=True, capture_output=True, text=True).stdout
    return float(out.strip())


def run_filter(pcm, filters, channels=m.CHANNELS):
    """`pcm` through ffmpeg's `filters`."""
    out = array.array("f")
    out.frombytes(subprocess.run(
        ["ffmpeg", "-v", "error", "-f", "f32le", "-ar", str(m.RATE), "-ac", str(channels),
         "-i", "-", "-af", filters, "-ar", str(m.RATE), "-ac", str(channels), "-f", "f32le", "-"],
        input=pcm.tobytes(), check=True, capture_output=True).stdout)
    return out


def measure(pcm, channels, filters):
    """What EBU R 128 says of `pcm`: ffmpeg's log."""
    return subprocess.run(
        ["ffmpeg", "-hide_banner", "-nostats", "-f", "f32le", "-ar", str(m.RATE),
         "-ac", str(channels), "-i", "-", "-af", filters, "-f", "null", "-"],
        input=pcm.tobytes(), check=True, capture_output=True).stderr.decode()


def loudness(pcm):
    """The integrated loudness of stereo `pcm`, in LUFS."""
    log = measure(pcm, m.CHANNELS, "ebur128")
    return float(re.findall(r"^\s+I:\s+(-?[\d.]+) LUFS", log, re.M)[-1])


def loudest(pcm):
    """The loudest 0.4 s of mono `pcm`, in LUFS."""
    log = measure(pcm, 1, "apad=pad_dur=1,ebur128")
    return max(float(x) for x in re.findall(r"\bM:\s*(-?[\d.]+)", log))


def turn(pcm, db):
    """`pcm` turned up by `db`, or by less if it would peak above PEAK."""
    gain = min(10 ** (db / 20), m.PEAK / max(abs(s) for s in pcm))
    return array.array("f", (s * gain for s in pcm))


def soften(pcm):
    """A bed without its hiss and its gusts."""
    pcm = run_filter(pcm, SOFTEN)
    return run_filter(turn(pcm, WORK_LUFS - loudness(pcm)), EVEN)


def make_bed(name, src, sounds, trim_db=0.0):
    total = length_s(src)
    if total < MIN_BED_S:
        sys.exit(f"{src} is {total:.1f} s; a bed needs at least {MIN_BED_S:.0f} s")
    cross = int(CROSS_S * m.RATE)
    loop = int((total - CROSS_S) * m.RATE) - 1
    pcm = m.decode(src, 0, total, 40)
    pcm = soften(pcm)
    loop = min(loop, len(pcm) // m.CHANNELS - cross)
    out = m.fold(pcm, loop, cross)
    out = turn(out, BED_LUFS + trim_db - loudness(out))
    os.makedirs(sounds, exist_ok=True)
    path = os.path.join(sounds, f"{name}.ogg")
    m.encode(out, path)
    print(f"{path}: {loop / m.RATE:.1f} s loop")


def make_call(name, n, src, sounds):
    pcm = m.decode(src, 0, length_s(src), 120, channels=1)
    out = m.fade(run_filter(pcm, CALL_SOFT, 1), m.CALL_IN_S, m.CALL_OUT_S)
    out = turn(out, CALL_PEAK_LUFS - loudest(out))
    calls = os.path.join(sounds, "calls")
    os.makedirs(calls, exist_ok=True)
    path = os.path.join(calls, f"{name}_{n}.ogg")
    m.encode(out, path, channels=1)
    print(f"{path}: {len(out) / m.RATE:.1f} s")


def main():
    args = sys.argv[1:]
    if len(args) in (4, 5) and args[0] == "bed":
        make_bed(args[1], args[2], args[3], float(args[4]) if len(args) == 5 else 0.0)
    elif len(args) == 5 and args[0] == "call" and args[2].isdigit() and int(args[2]) >= 1:
        make_call(args[1], int(args[2]), args[3], args[4])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
