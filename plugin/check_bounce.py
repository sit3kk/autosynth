"""Check the one-bar Acid host test described in README.md."""

import argparse
import struct
import wave
from pathlib import Path


def read(path):
    with wave.open(str(path)) as wav:
        rate = wav.getframerate()
        frames = wav.getnframes()
        if wav.getnchannels() != 2 or wav.getsampwidth() != 2:
            raise ValueError(f"{path}: expected stereo 16-bit PCM")
        if rate not in (44100, 48000, 96000) or not -2 <= frames - rate * 240 / 130 <= rate / 100:
            raise ValueError(f"{path}: expected one bar at 130 BPM, got {frames} at {rate} Hz")
        audio = wav.readframes(frames + 1)
        if len(audio) != frames * 4:
            raise ValueError(f"{path}: incomplete audio")
    step = rate * 15 / 130
    peaks = []
    for channel in zip(*struct.iter_unpack("<hh", audio)):
        peak = max(map(abs, channel))
        peaks.append(peak)
        if peak >= 32767:
            raise ValueError(f"{path}: full scale")
        for i in range(4):
            samples = channel[round((i + .25) * step):round((i + .75) * step)]
            if sum(abs(x) >= 100 for x in samples) < rate // 100:
                raise ValueError(f"{path}: quiet step {i+1}")
        if any(channel[round(8 * step):]):
            raise ValueError(f"{path}: nonzero second half")
    print(f"{path}: {rate} Hz, {frames} frames, peaks {peaks}")
    return rate, audio


def compare(first, second):
    if first.samefile(second):
        raise ValueError("use two separate exports")
    rate, a = read(first)
    other, b = read(second)
    if rate != other or len(a) != len(b):
        raise ValueError("different rates or lengths")
    if a != b:
        changed = [i for i in range(0, len(a), 4) if a[i:i+4] != b[i:i+4]]
        raise ValueError(f"{len(changed)} different frames, first {changed[0]//4}, last {changed[-1]//4}")
    print("identical PCM")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    args = parser.parse_args()
    try:
        compare(args.first, args.second)
    except (OSError, EOFError, ValueError, wave.Error) as error:
        parser.error(str(error))
