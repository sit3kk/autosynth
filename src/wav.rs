//! A WAV file of a render: 32-bit float, stereo.

/// The bytes of a stereo 32-bit float WAV file. A longer right or left side
/// is cut to the shorter one.
pub fn to_bytes(rate: u32, left: &[f32], right: &[f32]) -> Vec<u8> {
    let frames = left.len().min(right.len());
    let data = (frames * 8).min(u32::MAX as usize - 50) as u32;
    let mut b = Vec::with_capacity(58 + frames * 8);
    b.extend(b"RIFF");
    b.extend((50 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(18u32.to_le_bytes());
    b.extend(3u16.to_le_bytes()); // IEEE float
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend(rate.saturating_mul(8).to_le_bytes());
    b.extend(8u16.to_le_bytes());
    b.extend(32u16.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend(b"fact");
    b.extend(4u32.to_le_bytes());
    b.extend((frames as u32).to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for (l, r) in left.iter().zip(right) {
        b.extend(l.to_le_bytes());
        b.extend(r.to_le_bytes());
    }
    b
}
