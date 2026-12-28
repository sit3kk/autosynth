import tempfile
import unittest
import wave
from pathlib import Path

from check_bounce import compare


class Bounce(unittest.TestCase):
    def test_host_padding(self):
        with tempfile.TemporaryDirectory() as directory:
            a, b = [Path(directory) / name for name in ("a.wav", "b.wav")]
            for rate, frames in [(44100, 81627), (48000, 88846), (96000, 177231)]:
                active = round(rate * 60 / 130)
                for path in (a, b):
                    with wave.open(str(path), "wb") as w:
                        w.setparams((2, 2, rate, 0, "NONE", ""))
                        w.writeframes(bytes([1, 1, 1, 1]) * active + bytes(4 * (frames - active)))
                compare(a, b)

    def test_compare(self):
        with tempfile.TemporaryDirectory() as directory:
            a, b = [Path(directory) / name for name in ("a.wav", "b.wav")]
            signal = b"\x00\x01" * 2 * 20354
            quiet = bytes(4 * (81415 - 20354))

            def write(path, audio):
                with wave.open(str(path), "wb") as w:
                    w.setparams((2, 2, 44100, 0, "NONE", ""))
                    w.writeframes(audio)

            write(a, signal + quiet)
            write(b, signal + quiet)
            compare(a, b)
            clicks = bytearray(len(signal + quiet))
            for i in range(4):
                offset = 4 * round(44100 * 15 * (i + 0.5) / 130)
                clicks[offset:offset+4] = signal[:4]
            for audio, message in [
                (clicks, "quiet step"),
                (signal + quiet + b"ab", "incomplete"),
                (bytes(4) + signal[4:] + quiet, "different frames"),
                (signal + quiet[:-1] + b"\x01", "second half"),
                (bytes(len(signal)) + quiet, "quiet step"),
                (signal[:-2] + b"\x00\x80" + quiet, "full scale"),
                (signal, "one bar"),
                (signal + quiet + bytes(4 * 442), "one bar"),
            ]:
                write(b, audio)
                with self.assertRaisesRegex(ValueError, message):
                    compare(a, b)
