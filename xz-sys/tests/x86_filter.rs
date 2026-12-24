use xz_sys::{lzma_bcj_x86_decode, lzma_bcj_x86_encode};

fn encode(start_offset: u32, buf: &mut [u8]) -> usize {
    unsafe { lzma_bcj_x86_encode(start_offset, buf.as_mut_ptr(), buf.len()) }
}

fn decode(start_offset: u32, buf: &mut [u8]) -> usize {
    unsafe { lzma_bcj_x86_decode(start_offset, buf.as_mut_ptr(), buf.len()) }
}

#[test]
fn converts_calls_and_jumps_within_16_mib() {
    for opcode in [0xe8, 0xe9] {
        let input = [0x90, opcode, 0x10, 0x20, 0x30, 0x00, 0x90, 0x90, 0x90, 0x90];
        let mut buf = input;
        // The address of the instruction after the CALL is 0x1006.
        assert_eq!(encode(0x1000, &mut buf), 6);
        assert_eq!(buf[..6], [0x90, opcode, 0x16, 0x30, 0x30, 0x00]);
        assert_eq!(decode(0x1000, &mut buf), 6);
        assert_eq!(buf, input);
    }
    // Neither of these displacements is within the range.
    let input = [0xe8, 1, 2, 3, 4, 0xe9, 1, 2, 3, 0xfe, 0, 0, 0, 0];
    let mut buf = input;
    assert_eq!(encode(0x1000, &mut buf), 10);
    assert_eq!(buf, input);
}

// The first E8 is skipped because of AA, so AA must not become 00 or FF when the
// second one is converted, or the decoder would convert the first one.
#[test]
fn keeps_a_byte_that_stopped_a_conversion() {
    for start_offset in (0..=0xff_ffff).step_by(0x1_0001) {
        let input = [
            0xe8, 0x55, 0xe8, 0x55, 0xaa, 0x55, 0x00, 0x90, 0x90, 0x90, 0x90,
        ];
        let mut buf = input;
        encode(start_offset, &mut buf);
        assert_ne!(buf, input);
        assert!(buf[4] != 0x00 && buf[4] != 0xff);
        decode(start_offset, &mut buf);
        assert_eq!(buf, input);
    }
}

#[test]
fn round_trips_dense_opcodes() {
    let mut state = 1u32;
    let mut random = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state >> 16
    };
    const BYTES: [u8; 8] = [0xe8, 0xe9, 0x00, 0xff, 0x01, 0xfe, 0x55, 0xaa];
    for _ in 0..if cfg!(miri) { 200 } else { 50_000 } {
        let len = random() as usize % 40;
        let input: Vec<u8> = (0..len).map(|_| BYTES[random() as usize % 8]).collect();
        let start_offset = random() << 16 | random();
        let mut buf = input.clone();
        let encoded = encode(start_offset, &mut buf);
        assert_eq!(encoded, decode(start_offset, &mut buf));
        assert_eq!(buf, input);
    }
}

// Positions were compared modulo 2^32, so an opcode 4 GiB before another one
// counted as its neighbour. This only maps the pages it writes to on most systems,
// but it reads all of them.
#[test]
#[cfg(target_pointer_width = "64")]
#[ignore = "takes a minute without optimizations and 4 GiB of address space"]
fn filters_more_than_4_gib_at_once() {
    const FAR: usize = (1 << 32) + 1;
    let mut buf = vec![0u8; FAR + 16];
    buf[..5].copy_from_slice(&[0xe8, 0x55, 0x55, 0x55, 0x55]);
    buf[FAR..FAR + 5].copy_from_slice(&[0xe8, 0xfa, 0x00, 0xff, 0x00]);
    assert_eq!(encode(0, &mut buf), FAR + 12);
    assert_eq!(buf[..5], [0xe8, 0x55, 0x55, 0x55, 0x55]);
    // The next instruction is at FAR + 5, which is 6 modulo 2^32.
    assert_eq!(buf[FAR..FAR + 5], [0xe8, 0x00, 0x01, 0xff, 0x00]);
}
