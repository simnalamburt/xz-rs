use crate::common::alone_decoder::lzma_alone_decoder_init;
use crate::common::lzip_decoder::lzma_lzip_decoder_init;
use crate::types::*;
pub type auto_decoder_seq = c_uint;
pub const SEQ_FINISH: auto_decoder_seq = 2;
pub const SEQ_CODE: auto_decoder_seq = 1;
pub const SEQ_INIT: auto_decoder_seq = 0;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_auto_coder {
    pub next: lzma_next_coder,
    pub memlimit: u64,
    pub flags: u32,
    pub sequence: auto_decoder_seq,
}
unsafe fn auto_decode(
    coder: &mut lzma_auto_coder,
    allocator: Allocator<'_>,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    action: lzma_action,
) -> lzma_ret {
    match coder.sequence {
        0 => {
            if *in_pos >= in_size {
                return LZMA_OK;
            }
            coder.sequence = SEQ_CODE;
            if *input.add(*in_pos) == 0xfd {
                let ret: lzma_ret = lzma_stream_decoder_init(
                    ::core::ptr::addr_of_mut!(coder.next),
                    allocator,
                    coder.memlimit,
                    coder.flags,
                );
                if ret != LZMA_OK {
                    return ret;
                }
            } else if *input.add(*in_pos) == 0x4c {
                let ret: lzma_ret = lzma_lzip_decoder_init(
                    ::core::ptr::addr_of_mut!(coder.next),
                    allocator,
                    coder.memlimit,
                    coder.flags,
                );
                if ret != LZMA_OK {
                    return ret;
                }
            } else {
                let ret: lzma_ret = lzma_alone_decoder_init(
                    ::core::ptr::addr_of_mut!(coder.next),
                    allocator,
                    coder.memlimit,
                    true,
                );
                if ret != LZMA_OK {
                    return ret;
                }
                if coder.flags & LZMA_TELL_NO_CHECK as u32 != 0 {
                    return LZMA_NO_CHECK;
                }
                if coder.flags & LZMA_TELL_ANY_CHECK as u32 != 0 {
                    return LZMA_GET_CHECK;
                }
            }
        }
        1 | 2 => {}
        _ => return LZMA_PROG_ERROR,
    }
    if coder.sequence != SEQ_FINISH {
        let ret: lzma_ret = coder.next.code(
            allocator, input, in_pos, in_size, out, out_pos, out_size, action,
        );
        if ret != LZMA_STREAM_END || coder.flags & LZMA_CONCATENATED as u32 == 0 {
            return ret;
        }
        coder.sequence = SEQ_FINISH;
    }
    if *in_pos < in_size {
        return LZMA_DATA_ERROR;
    }
    if action == LZMA_FINISH {
        LZMA_STREAM_END
    } else {
        LZMA_OK
    }
}
unsafe fn auto_decoder_end(coder: &mut lzma_auto_coder, allocator: Allocator<'_>) {
    lzma_next_end(::core::ptr::addr_of_mut!(coder.next), allocator);
}
unsafe fn auto_decoder_get_check(coder: &lzma_auto_coder) -> lzma_check {
    coder.next.get_check().unwrap_or(LZMA_CHECK_NONE)
}
pub unsafe fn lzma_auto_decoder(strm: &mut lzma_stream, memlimit: u64, flags: u32) -> lzma_ret {
    let ret: lzma_ret = lzma_strm_init(strm);
    if ret != LZMA_OK {
        return ret;
    }
    let ret: lzma_ret = auto_decoder_init(
        ::core::ptr::addr_of_mut!((*(*strm).internal).next),
        crate::common::common::lzma_stream_allocator(strm),
        memlimit,
        flags,
    );
    if ret != LZMA_OK {
        lzma_end(strm);
        return ret;
    }
    (*(*strm).internal).supported_actions[LZMA_RUN as usize] = true;
    (*(*strm).internal).supported_actions[LZMA_FINISH as usize] = true;
    LZMA_OK
}
unsafe fn auto_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    memlimit: u64,
    flags: u32,
) -> lzma_ret {
    lzma_next_coder_init!(auto_decoder_init, next, allocator);
    if flags & !(LZMA_SUPPORTED_FLAGS as u32) != 0 {
        return LZMA_OPTIONS_ERROR;
    }
    let mut coder: *mut lzma_auto_coder = (*next).coder_as::<lzma_auto_coder>();
    if coder.is_null() {
        coder = crate::alloc::internal_alloc_object::<lzma_auto_coder>(allocator);
        if coder.is_null() {
            return LZMA_MEM_ERROR;
        }
        (*next).set_coder(coder);
        (*coder).next = LZMA_NEXT_CODER_INIT;
    }
    // Do not keep what an earlier use left allocated if it is over the new limit.
    if (*coder)
        .next
        .memusage()
        .is_some_and(|(memusage, _)| memusage > memlimit)
    {
        lzma_next_end(::core::ptr::addr_of_mut!((*coder).next), allocator);
    }
    (*coder).memlimit = if 1 > memlimit { 1 } else { memlimit };
    (*coder).flags = flags;
    (*coder).sequence = SEQ_INIT;
    LZMA_OK
}
impl NextCoder for lzma_auto_coder {
    unsafe fn code(
        &mut self,
        allocator: Allocator<'_>,
        input: *const u8,
        in_pos: *mut size_t,
        in_size: size_t,
        out: *mut u8,
        out_pos: *mut size_t,
        out_size: size_t,
        action: lzma_action,
    ) -> lzma_ret {
        auto_decode(
            self, allocator, input, in_pos, in_size, out, out_pos, out_size, action,
        )
    }
    unsafe fn end(&mut self, allocator: Allocator<'_>) {
        auto_decoder_end(self, allocator)
    }
    unsafe fn get_check(&self) -> Option<lzma_check> {
        Some(auto_decoder_get_check(self))
    }
    unsafe fn memusage(&self) -> Option<(u64, u64)> {
        // In SEQ_INIT, `next` is what an earlier use left allocated. Its limit may be
        // another one, but it counts as used.
        let memusage = match self.next.memusage() {
            Some((memusage, memlimit)) => {
                debug_assert!(self.sequence == SEQ_INIT || memlimit == self.memlimit);
                memusage
            }
            None => LZMA_MEMUSAGE_BASE,
        };
        Some((memusage, self.memlimit))
    }
    unsafe fn set_memlimit(&mut self, memlimit: u64) {
        self.next.set_memlimit(memlimit);
        self.memlimit = memlimit;
    }
}
