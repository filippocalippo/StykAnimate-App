//! [`styk_zlib::compress_chromium`] against the zlib inside Node, Chrome and Electron (Chromium's fork).
//!
//! The table was recorded once with Node v24.11.0 (`process.versions.zlib` 1.3.1-470d3a2): each input is built by
//! [`input`] (the same integer-exact generator in JavaScript), compressed with `new CompressionStream('deflate')`, and its
//! output's length and CRC-32 written down. The inputs are what a picture's PNG scanlines look like: noise, gradients, flat
//! areas and a mix, in sizes that cross block boundaries and window slides. Canonical zlib gives other bytes for most of them.

/// A picture's scanlines (a filter byte, then `w * ch` bytes, per row) of one of four kinds.
fn input(kind: u32, w: usize, h: usize, ch: usize, seed: u32) -> Vec<u8> {
    let mut s = if seed == 0 { 1 } else { seed };
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let stride = w * ch;
    let mut bytes = vec![0u8; (stride + 1) * h];
    for y in 0..h {
        for x in 0..stride {
            let value = match kind {
                0 => next(),
                1 => (x + y) as u32,
                2 => {
                    if ((x >> 4) ^ (y >> 4)) & 1 != 0 {
                        255
                    } else if x % ch == ch - 1 {
                        255
                    } else {
                        30
                    }
                }
                _ => {
                    if next() % 7 == 0 {
                        next()
                    } else {
                        ((x * 3 + y) >> 2) as u32
                    }
                }
            };
            bytes[y * (stride + 1) + 1 + x] = value as u8;
        }
    }
    bytes
}

#[test]
fn chromium_streams_are_nodes_bytes() {
    #[rustfmt::skip]
    let recorded: [(u32, usize, usize, usize, usize, u32); 32] = [
        (0, 1, 1, 4, 13, 0x1d63f308),
        (1, 1, 1, 4, 13, 0xc90d9115),
        (2, 1, 1, 4, 13, 0x6cfd7907),
        (3, 1, 1, 4, 13, 0x2882c5cb),
        (0, 3, 2, 3, 29, 0x470a4c44),
        (1, 3, 2, 3, 20, 0x4cfce003),
        (2, 3, 2, 3, 16, 0x5976b082),
        (3, 3, 2, 3, 28, 0xbef356c7),
        (0, 16, 16, 4, 1051, 0x245637d4),
        (1, 16, 16, 4, 129, 0xa312a9f6),
        (2, 16, 16, 4, 29, 0x556fc614),
        (3, 16, 16, 4, 619, 0xc6f30c14),
        (0, 64, 64, 3, 12363, 0x8d18327c),
        (1, 64, 64, 3, 475, 0x97efab5a),
        (2, 64, 64, 3, 108, 0xf19bc9b1),
        (3, 64, 64, 3, 6183, 0x79e8b410),
        (0, 200, 150, 4, 120196, 0x81372e58),
        (1, 200, 150, 4, 1113, 0x0b3bea45),
        (2, 200, 150, 4, 557, 0x54ab00a2),
        (3, 200, 150, 4, 54205, 0x1ac24fa1),
        (0, 513, 77, 3, 118626, 0x6631552a),
        (1, 513, 77, 3, 923, 0x4ff5e581),
        (2, 513, 77, 3, 563, 0xb08c3aa2),
        (3, 513, 77, 3, 52747, 0xefdc7b59),
        (0, 300, 700, 4, 840966, 0xdd526b51),
        (1, 300, 700, 4, 6161, 0x71ad2f4a),
        (2, 300, 700, 4, 3396, 0x3ec2b73f),
        (3, 300, 700, 4, 373443, 0x47ad4868),
        (0, 700, 300, 3, 630501, 0x5942f844),
        (1, 700, 300, 3, 3388, 0x90163541),
        (2, 700, 300, 3, 2812, 0x756e245a),
        (3, 700, 300, 3, 280361, 0x747f4437),
    ];
    let mut canonical_differs = 0;
    for (kind, w, h, ch, length, crc) in recorded {
        let data = input(kind, w, h, ch, (w * 31 + h * 7) as u32 + kind);
        let stream = styk_zlib::compress_chromium(&data);
        assert_eq!((stream.len(), styk_zlib::crc32(&stream)), (length, crc), "kind {kind}, {w}x{h}x{ch}");
        let back = styk_zlib::inflate(&stream, data.len() + 1).expect("a stream it wrote");
        assert_eq!(back.data, data);
        canonical_differs += usize::from(styk_zlib::compress(&data) != stream);
    }
    // The two hashes really choose different matches, so a mix-up of the two modes cannot pass.
    assert!(canonical_differs >= 10, "{canonical_differs}");
}
