pub mod arm;
pub mod arm64;
pub mod armthumb;
pub mod ia64;
pub mod powerpc;
pub mod riscv;
pub mod simple_coder;
pub mod simple_decoder;
pub mod simple_encoder;
pub mod sparc;
mod word_filter;
pub mod x86;

#[cfg(test)]
mod tests {
    use crate::types::size_t;

    fn relative(address: u32, position: u32, is_encoder: bool) -> u32 {
        if is_encoder {
            address.wrapping_add(position)
        } else {
            address.wrapping_sub(position)
        }
    }

    /// arm64.c, one instruction at a time.
    fn arm64(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> usize {
        for (i, word) in buffer.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let pc = now_pos.wrapping_add(4 * i as u32);
            let instr = u32::from_le_bytes(*word);
            if instr >> 26 == 0x25 {
                let address = relative(instr, pc >> 2, is_encoder) & 0x3ffffff;
                *word = (0x94000000 | address).to_le_bytes();
            } else if instr & 0x9f000000 == 0x90000000 {
                let src = instr >> 29 & 3 | instr >> 3 & 0x1ffffc;
                if src.wrapping_add(0x20000) & 0x1c0000 == 0 {
                    let dest = relative(src, pc >> 12, is_encoder);
                    let sign = 0u32.wrapping_sub(dest & 0x20000) & 0xe00000;
                    let address = (dest & 3) << 29 | (dest & 0x3fffc) << 3 | sign;
                    *word = (instr & 0x9000001f | address).to_le_bytes();
                }
            }
        }
        buffer.len() & !3
    }

    /// armthumb.c, one instruction at a time.
    fn armthumb(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> usize {
        let mut i = 0;
        while i + 4 <= buffer.len() {
            let b: [u32; 4] = core::array::from_fn(|k| u32::from(buffer[i + k]));
            if b[1] & 0xf8 == 0xf0 && b[3] & 0xf8 == 0xf8 {
                let src = ((b[1] & 7) << 19 | b[0] << 11 | (b[3] & 7) << 8 | b[2]) << 1;
                let pc = now_pos.wrapping_add(i as u32).wrapping_add(4);
                let dest = relative(src, pc, is_encoder) >> 1;
                buffer[i + 1] = 0xf0 | (dest >> 19) as u8 & 7;
                buffer[i] = (dest >> 11) as u8;
                buffer[i + 3] = 0xf8 | (dest >> 8) as u8 & 7;
                buffer[i + 2] = dest as u8;
                i += 2;
            }
            i += 2;
        }
        i
    }

    /// ia64.c, one instruction at a time.
    fn ia64(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> usize {
        for (i, bytes) in buffer.as_chunks_mut::<16>().0.iter_mut().enumerate() {
            let slots: &[u32] = match bytes[0] & 0x1f {
                0x10 | 0x11 | 0x18 | 0x19 | 0x1c | 0x1d => &[2],
                0x12 | 0x13 => &[1, 2],
                0x16 | 0x17 => &[0, 1, 2],
                _ => &[],
            };
            for slot in slots {
                let shift = 5 + 41 * slot;
                let bundle = u128::from_le_bytes(*bytes);
                let instr = bundle >> shift;
                if instr >> 37 & 0xf == 5 && instr >> 9 & 7 == 0 {
                    let src = (instr >> 13 & 0xfffff | (instr >> 36 & 1) << 20) as u32;
                    let position = now_pos.wrapping_add(16 * i as u32);
                    let dest = u128::from(relative(src << 4, position, is_encoder) >> 4);
                    let address = (dest & 0xfffff) << 13 | (dest & 0x100000) << 16;
                    let rest = bundle & !(0x8fffff << 13 << shift);
                    *bytes = (rest | address << shift).to_le_bytes();
                }
            }
        }
        buffer.len() & !15
    }

    type Filter = unsafe fn(*mut core::ffi::c_void, u32, bool, *mut u8, size_t) -> size_t;

    /// `change` makes instructions that are converted likely in the random `word`.
    fn compare(
        filter: Filter,
        reference: fn(u32, bool, &mut [u8]) -> usize,
        change: fn(u32, usize) -> u32,
    ) {
        let mut state = 1u32;
        let mut random = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state >> 16 | state << 16
        };
        for size in (0..200).chain([1000, 4099]) {
            for is_encoder in [false, true] {
                let mut data: Vec<u8> = (0..size / 4 + 1)
                    .flat_map(|i| {
                        let word = random();
                        let word = if random() % 4 == 0 {
                            change(word, i)
                        } else {
                            word
                        };
                        word.to_le_bytes()
                    })
                    .take(size)
                    .collect();
                let mut expected = data.clone();
                let now_pos = random() & !15;
                let done = reference(now_pos, is_encoder, &mut expected);
                // SAFETY: the pointer and the size are those of `data`.
                let result = unsafe {
                    filter(
                        core::ptr::null_mut(),
                        now_pos,
                        is_encoder,
                        data.as_mut_ptr(),
                        size as size_t,
                    )
                };
                assert_eq!(result as usize, done, "size={size}");
                assert!(data == expected, "size={size} is_encoder={is_encoder}");
            }
        }
    }

    #[test]
    fn arm64_is_as_in_c() {
        compare(super::arm64::arm64_code, arm64, |word, _| match word % 3 {
            0 => 0x94000000 | word >> 6,
            1 => 0x90000000 | word & 0x60ffffff,
            _ => 0x90000000 | word & 0x600fffff,
        });
    }

    #[test]
    fn armthumb_is_as_in_c() {
        compare(super::armthumb::armthumb_code, armthumb, |word, _| {
            let bl = 0xf800f000 | word & 0x07ff07ff;
            if word >> 31 == 0 {
                bl
            } else {
                bl.rotate_left(16)
            }
        });
    }

    #[test]
    fn ia64_is_as_in_c() {
        compare(super::ia64::ia64_code, ia64, |word, i| match i % 4 {
            0 => word & !(7 << 14) & !0x1f | 0x16,
            1 => word & !(0xf << 10 | 7 << 23) | 5 << 10,
            2 => word & !(0xf << 19) | 5 << 19,
            _ => word & !(0xf << 28 | 7) | 5 << 28,
        });
    }
}
