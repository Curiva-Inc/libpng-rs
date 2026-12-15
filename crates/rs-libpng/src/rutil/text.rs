//! pngrutil.c: the handlers that go through `read_buffer` or the zstream (iCCP, sPLT, tEXt, zTXt, iTXt) and
//! `png_handle_unknown` with its user callback and unknown chunk cache.
// C: pngrutil.c

use super::*;

/// Message from `zstream.msg` as an owned string (the C passes the pointer on; `png_zstream_error` always sets it).
fn zmsg(png: &Png) -> String {
    png.zstream.msg.clone().unwrap_or_default()
}

impl Png {
    /// `png_handle_iCCP`
    // C: pngrutil.c:png_handle_iCCP
    pub(super) fn handle_iccp(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let mut length = length;
        let mut errmsg: Option<String> = None; // error message output, or no error
        let mut finished = false; // crc checked

        // PNGv3: allow PNG files with both sRGB and iCCP because the PNG spec only ever said that there "should"
        // be only one, not "shall".
        'body: {
            // Find the keyword; the keyword plus separator and compression method bytes can be at most 81
            // characters long.
            let mut keyword = [0u8; 81];
            let mut read_length: u32 = 81; // maximum
            if read_length > length {
                read_length = length;
            }
            self.crc_read(&mut keyword[..read_length as usize])?;
            length -= read_length;
            if length < LZ77_MIN {
                self.crc_finish(length)?;
                self.chunk_benign_error("too short")?;
                return Ok(HandleResult::Error);
            }
            let mut keyword_length: u32 = 0;
            while keyword_length < 80
                && keyword_length < read_length
                && keyword[keyword_length as usize] != 0
            {
                keyword_length += 1;
            }
            // TODO in the C: make the keyword checking common
            if !(1..=79).contains(&keyword_length) {
                errmsg = Some("bad keyword".to_string());
                break 'body;
            }
            // We only understand '0' compression - deflate - so if we get a different value we can't safely decode
            // the chunk.
            if !(keyword_length + 1 < read_length
                && keyword[keyword_length as usize + 1] == PNG_COMPRESSION_TYPE_BASE)
            {
                errmsg = Some("bad compression method".to_string()); // or missing
                break 'body;
            }
            read_length -= keyword_length + 2;

            if self.inflate_claim(CHUNK_iCCP) != Z_OK {
                // png_inflate_claim failed
                errmsg = Some(zmsg(self));
                break 'body;
            }
            let mut profile_header = [0u8; 132];
            let mut local_buffer = [0u8; PNG_INFLATE_BUF_SIZE];
            let mut size: usize = profile_header.len();
            let kw_start = keyword_length as usize + 2;

            self.zstream.input = keyword[kw_start..kw_start + read_length as usize].to_vec();
            self.zstream.in_pos = 0;
            self.inflate_read(
                &mut local_buffer,
                PNG_INFLATE_BUF_SIZE,
                &mut length,
                &mut profile_header,
                &mut size,
                false, // finish: don't, because the output is too small
            )?;

            if size == 0 {
                // We have the ICC profile header; do the basic header checks.
                let profile_length = get_uint_32(&profile_header);
                let name = &keyword[..keyword_length as usize];
                // The length is apparently ok if png_icc_check_length returns true (it output an error if not),
                // then we can check the 132 byte header.
                if self.icc_check_length(name, profile_length)?
                    && self.icc_check_header(
                        name,
                        profile_length,
                        &profile_header,
                        i32::from(self.color_type),
                    )?
                {
                    // Now read the tag table; a variable size buffer is needed at this point, allocate one for
                    // the whole profile. The header check has already validated that none of this stuff will
                    // overflow.
                    let tag_count = get_uint_32(&profile_header[128..]);
                    if self.read_buffer(profile_length as usize) {
                        let mut profile = self.read_buffer.take().unwrap_or_default();
                        let mut st = IccpState::default();
                        let r = self.iccp_profile(
                            info,
                            name,
                            profile_length,
                            tag_count,
                            &profile_header,
                            &mut profile,
                            &mut local_buffer,
                            &mut length,
                            &mut st,
                        );
                        // The profile stays in the read buffer (reused for subsequent chunks) unless it was stolen.
                        if !st.stolen {
                            self.read_buffer = Some(profile);
                        }
                        r?;
                        finished = st.finished;
                        errmsg = st.errmsg;
                        if st.handled_ok {
                            self.inflate_detach_buffers();
                            self.zowner = 0;
                            return Ok(HandleResult::Ok);
                        }
                    } else {
                        errmsg = Some("out of memory".to_string());
                    }
                }
            } else {
                // profile truncated
                errmsg = Some(zmsg(self));
            }
            // Release the claimed stream.
            self.inflate_detach_buffers();
            self.zowner = 0;
        }

        // Failure: the reason is in 'errmsg'
        if !finished {
            self.crc_finish(length)?;
        }
        if let Some(m) = errmsg {
            // else already output
            self.chunk_benign_error(m)?;
        }
        Ok(HandleResult::Error)
    }

    /// The tag table and body part of `png_handle_iCCP`, after the header checks passed.
    // C: pngrutil.c:png_handle_iCCP
    #[allow(clippy::too_many_arguments)]
    fn iccp_profile(
        &mut self,
        info: &mut Info,
        name: &[u8],
        profile_length: u32,
        tag_count: u32,
        profile_header: &[u8; 132],
        profile: &mut Vec<u8>,
        local_buffer: &mut [u8; PNG_INFLATE_BUF_SIZE],
        length: &mut u32,
        st: &mut IccpState,
    ) -> Result<()> {
        profile[..132].copy_from_slice(profile_header);
        let mut size: usize = 12usize.wrapping_mul(tag_count as usize);
        let tag_end = 132 + size;
        self.inflate_read(
            local_buffer,
            PNG_INFLATE_BUF_SIZE,
            length,
            profile.get_mut(132..tag_end).unwrap_or(&mut []),
            &mut size,
            false,
        )?;
        // Still expect a buffer error because we expect there to be some tag data!
        if size != 0 {
            // profile truncated
            st.errmsg = Some(zmsg(self));
            return Ok(());
        }
        if !self.icc_check_tag_table(name, profile_length, profile)? {
            return Ok(()); // png_icc_check_tag_table output an error
        }
        // The profile has been validated for basic security issues, so read the whole thing in.
        size = profile_length as usize - 132 - 12 * tag_count as usize;
        self.inflate_read(
            local_buffer,
            PNG_INFLATE_BUF_SIZE,
            length,
            profile
                .get_mut(tag_end..profile_length as usize)
                .unwrap_or(&mut []),
            &mut size,
            true, // finish
        )?;
        if *length > 0 && self.flags & PNG_FLAG_BENIGN_ERRORS_WARN == 0 {
            st.errmsg = Some("extra compressed data".to_string());
        } else if size == 0 {
            // But otherwise allow extra data:
            if *length > 0 {
                // This can be handled completely, so keep going.
                self.chunk_warning("extra compressed data");
            }
            self.crc_finish(*length)?;
            st.finished = true;
            // Steal the profile for info_ptr.
            self.free_data(info, PNG_FREE_ICCP, 0);
            if self.malloc_zeroed(name.len() + 1).is_some() {
                info.iccp_name = name.to_vec();
                info.iccp_proflen = profile_length;
                let mut p = std::mem::take(profile);
                p.truncate(profile_length as usize);
                info.iccp_profile = p;
                // png_ptr->read_buffer = NULL; /*steal*/ (read_buffer_size is left alone like the C)
                self.read_buffer = None;
                st.stolen = true;
                info.free_me |= PNG_FREE_ICCP;
                info.valid |= PNG_INFO_iCCP;
            } else {
                st.errmsg = Some("out of memory".to_string());
            }
            if st.errmsg.is_none() {
                st.handled_ok = true;
                return Ok(());
            }
        }
        if st.errmsg.is_none() {
            st.errmsg = Some(zmsg(self));
        }
        Ok(())
    }
}

/// Outcome of the profile body of `png_handle_iCCP`.
#[derive(Default)]
struct IccpState {
    errmsg: Option<String>,
    finished: bool,
    stolen: bool,
    handled_ok: bool,
}

impl Png {
    /// `png_handle_sPLT`
    // C: pngrutil.c:png_handle_sPLT
    pub(super) fn handle_splt(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        // PNG_USER_LIMITS_SUPPORTED
        if self.user_chunk_cache_max != 0 {
            if self.user_chunk_cache_max == 1 {
                self.crc_finish(length)?;
                return Ok(HandleResult::Error);
            }
            self.user_chunk_cache_max -= 1;
            if self.user_chunk_cache_max == 1 {
                self.warning("No space in chunk cache for sPLT");
                self.crc_finish(length)?;
                return Ok(HandleResult::Error);
            }
        }
        if !self.read_buffer(length as usize + 1) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        let skip = 0;
        if self.crc_finish(skip)? {
            return Ok(HandleResult::Error);
        }
        let mut buffer = self.read_buffer.take().unwrap_or_default();
        buffer[length as usize] = 0;
        let r = self.handle_splt_body(info, &buffer, length);
        self.read_buffer = Some(buffer);
        r
    }

    fn handle_splt_body(
        &mut self,
        info: &mut Info,
        buffer: &[u8],
        length: u32,
    ) -> Result<HandleResult> {
        let length = length as usize;
        let mut entry_start = 0usize;
        while buffer[entry_start] != 0 {
            // Empty loop to find end of name
            entry_start += 1;
        }
        entry_start += 1;
        // A sample depth should follow the separator, and we should be on it
        if length < 2 || entry_start > length - 2 {
            self.warning("malformed sPLT chunk");
            return Ok(HandleResult::Error);
        }
        let depth = buffer[entry_start];
        entry_start += 1;
        let entry_size: usize = if depth == 8 { 6 } else { 10 };
        // This must fit in a png_uint_32 because it is derived from the original chunk data length.
        let data_length = length - entry_start;
        // Integrity-check the data length
        if data_length % entry_size != 0 {
            self.warning("sPLT chunk has bad length");
            return Ok(HandleResult::Error);
        }
        let dl = data_length / entry_size;
        let max_dl = usize::MAX / std::mem::size_of::<SPltEntry>();
        if dl > max_dl {
            self.warning("sPLT chunk too long");
            return Ok(HandleResult::Error);
        }
        let nentries = dl;
        if self
            .malloc_warn_zeroed(nentries * std::mem::size_of::<SPltEntry>())
            .is_none()
        {
            self.warning("sPLT chunk requires too much memory");
            return Ok(HandleResult::Error);
        }
        let mut entries = Vec::with_capacity(nentries);
        for _ in 0..nentries {
            let mut pp = SPltEntry::default();
            if depth == 8 {
                pp.red = u16::from(buffer[entry_start]);
                pp.green = u16::from(buffer[entry_start + 1]);
                pp.blue = u16::from(buffer[entry_start + 2]);
                pp.alpha = u16::from(buffer[entry_start + 3]);
                entry_start += 4;
            } else {
                pp.red = get_uint_16(&buffer[entry_start..]);
                pp.green = get_uint_16(&buffer[entry_start + 2..]);
                pp.blue = get_uint_16(&buffer[entry_start + 4..]);
                pp.alpha = get_uint_16(&buffer[entry_start + 6..]);
                entry_start += 8;
            }
            pp.frequency = get_uint_16(&buffer[entry_start..]);
            entry_start += 2;
            entries.push(pp);
        }
        // Discard all chunk data except the name and stash that
        let new_palette = SPlt {
            name: cstr(buffer).to_vec(),
            depth,
            entries,
        };
        self.set_sPLT(info, &[new_palette])?;
        Ok(HandleResult::Ok)
    }

    /// The `user_chunk_cache_max` accounting that opens png_handle_tEXt / zTXt / iTXt. `Some(r)` = return `r`.
    // C: pngrutil.c:png_handle_tEXt (PNG_USER_LIMITS_SUPPORTED)
    fn text_chunk_cache(&mut self, length: u32) -> Result<Option<HandleResult>> {
        if self.user_chunk_cache_max != 0 {
            if self.user_chunk_cache_max == 1 {
                self.crc_finish(length)?;
                return Ok(Some(HandleResult::Error));
            }
            self.user_chunk_cache_max -= 1;
            if self.user_chunk_cache_max == 1 {
                self.crc_finish(length)?;
                self.chunk_benign_error("no space in chunk cache")?;
                return Ok(Some(HandleResult::Error));
            }
        }
        Ok(None)
    }

    /// `png_handle_tEXt`
    // C: pngrutil.c:png_handle_tEXt
    pub(super) fn handle_text(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        if let Some(r) = self.text_chunk_cache(length)? {
            return Ok(r);
        }
        if !self.read_buffer(length as usize + 1) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        let skip = 0;
        if self.crc_finish(skip)? {
            return Ok(HandleResult::Error);
        }
        let length = length as usize;
        let text_info = {
            let buffer = self
                .read_buffer
                .as_mut()
                .ok_or_else(|| PngError::new("internal error"))?;
            buffer[length] = 0;
            let key = &buffer[..];
            let mut text = 0usize;
            while key[text] != 0 {
                // Empty loop to find end of key
                text += 1;
            }
            let key_len = text;
            if text != length {
                text += 1;
            }
            let text_bytes = cstr(&buffer[text..]).to_vec();
            Text {
                compression: PNG_TEXT_COMPRESSION_NONE,
                key: buffer[..key_len].to_vec(),
                lang: None,
                lang_key: None,
                itxt_length: 0,
                text_length: text_bytes.len(),
                text: Some(text_bytes),
            }
        };
        if self.set_text_2(info, &[text_info])? == 0 {
            return Ok(HandleResult::Ok);
        }
        self.chunk_benign_error("out of memory")?;
        Ok(HandleResult::Error)
    }

    /// `png_handle_zTXt`
    // C: pngrutil.c:png_handle_zTXt
    pub(super) fn handle_ztxt(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let errmsg: Option<String>;
        if let Some(r) = self.text_chunk_cache(length)? {
            return Ok(r);
        }
        // Note, "length" is sufficient here; we won't be adding a null terminator later.
        if !self.read_buffer(length as usize) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        // TODO in the C: also check that the keyword contents match the spec!
        let (keyword_length, byte_after) = {
            let buffer = self.read_buffer.as_deref().unwrap_or(&[]);
            let mut kl: u32 = 0;
            while kl < length && buffer[kl as usize] != 0 {
                kl += 1;
            }
            (kl, buffer.get(kl as usize + 1).copied().unwrap_or(0))
        };
        if keyword_length > 79 || keyword_length < 1 {
            errmsg = Some("bad keyword".to_string());
        } else if keyword_length + 3 > length {
            // zTXt must have some LZ data after the keyword, although it may expand to zero bytes; we need a '\0' at
            // the end of the keyword, the compression type then the LZ data:
            errmsg = Some("truncated".to_string());
        } else if byte_after != PNG_COMPRESSION_TYPE_BASE {
            errmsg = Some("unknown compression type".to_string());
        } else {
            let mut uncompressed_length: usize = usize::MAX;
            // TODO in the C: at present png_decompress_chunk imposes a single application level memory limit,
            // this should be split to different values for iCCP and text chunks.
            if self.decompress_chunk(length, keyword_length + 2, &mut uncompressed_length, true)?
                == Z_STREAM_END
            {
                match self.read_buffer.as_mut() {
                    None => errmsg = Some("Read failure in png_handle_zTXt".to_string()),
                    Some(buffer) => {
                        // It worked; read_buffer now looks like a tEXt chunk except for the extra compression
                        // type byte and the fact that it isn't necessarily '\0' terminated.
                        let kl = keyword_length as usize;
                        buffer[uncompressed_length + (kl + 2)] = 0;
                        let text = Text {
                            compression: PNG_TEXT_COMPRESSION_zTXt,
                            key: buffer[..kl].to_vec(),
                            text: Some(buffer[kl + 2..kl + 2 + uncompressed_length].to_vec()),
                            text_length: uncompressed_length,
                            itxt_length: 0,
                            lang: None,
                            lang_key: None,
                        };
                        if self.set_text_2(info, &[text])? == 0 {
                            return Ok(HandleResult::Ok);
                        }
                        errmsg = Some("out of memory".to_string());
                    }
                }
            } else {
                errmsg = Some(zmsg(self));
            }
        }
        self.chunk_benign_error(errmsg.unwrap_or_default())?;
        Ok(HandleResult::Error)
    }

    /// `png_handle_iTXt`
    // C: pngrutil.c:png_handle_iTXt
    pub(super) fn handle_itxt(&mut self, info: &mut Info, length: u32) -> Result<HandleResult> {
        let mut errmsg: Option<String> = None;
        if let Some(r) = self.text_chunk_cache(length)? {
            return Ok(r);
        }
        if !self.read_buffer(length as usize + 1) {
            self.crc_finish(length)?;
            self.chunk_benign_error("out of memory")?;
            return Ok(HandleResult::Error);
        }
        self.crc_read_buffer(length as usize)?;
        if self.crc_finish(0)? {
            return Ok(HandleResult::Error);
        }
        if let Some(b) = self.read_buffer.as_mut() {
            b[length as usize] = 0;
        }
        let buf_at = |png: &Png, i: u32| -> u8 {
            png.read_buffer
                .as_deref()
                .and_then(|b| b.get(i as usize))
                .copied()
                .unwrap_or(0)
        };

        // First the keyword.
        let mut prefix_length: u32 = 0;
        while prefix_length < length && buf_at(self, prefix_length) != 0 {
            prefix_length += 1;
        }
        // Perform a basic check on the keyword length here.
        if prefix_length > 79 || prefix_length < 1 {
            errmsg = Some("bad keyword".to_string());
        } else if prefix_length + 5 > length {
            // Expect keyword, compression flag, compression type, language, translated keyword (both may be empty
            // but are 0 terminated) then the text, which may be empty.
            errmsg = Some("truncated".to_string());
        } else if buf_at(self, prefix_length + 1) == 0
            || (buf_at(self, prefix_length + 1) == 1
                && buf_at(self, prefix_length + 2) == PNG_COMPRESSION_TYPE_BASE)
        {
            let compressed = buf_at(self, prefix_length + 1) != 0;
            let mut uncompressed_length: usize = 0;

            // Now the language tag
            prefix_length += 3;
            let language_offset = prefix_length;
            while prefix_length < length && buf_at(self, prefix_length) != 0 {
                prefix_length += 1;
            }
            // WARNING: the length may be invalid here, this is checked below.
            prefix_length += 1;
            let translated_keyword_offset = prefix_length;
            while prefix_length < length && buf_at(self, prefix_length) != 0 {
                prefix_length += 1;
            }
            // prefix_length should now be at the trailing '\0' of the translated keyword, but it may already be
            // over the end.
            prefix_length += 1;

            if !compressed && prefix_length <= length {
                uncompressed_length = (length - prefix_length) as usize;
            } else if compressed && prefix_length < length {
                uncompressed_length = usize::MAX;
                // TODO in the C: at present png_decompress_chunk imposes a single application level memory
                // limit, this should be split to different values for iCCP and text chunks.
                if self.decompress_chunk(length, prefix_length, &mut uncompressed_length, true)?
                    != Z_STREAM_END
                {
                    errmsg = Some(zmsg(self));
                }
            } else {
                errmsg = Some("truncated".to_string());
            }

            if errmsg.is_none() {
                let buffer = self
                    .read_buffer
                    .as_mut()
                    .ok_or_else(|| PngError::new("internal error"))?;
                buffer[uncompressed_length + prefix_length as usize] = 0;
                let (lo, ko, pl) = (
                    language_offset as usize,
                    translated_keyword_offset as usize,
                    prefix_length as usize,
                );
                let key_len = cstr(&buffer[..]).len();
                let text = Text {
                    compression: if compressed {
                        PNG_ITXT_COMPRESSION_zTXt
                    } else {
                        PNG_ITXT_COMPRESSION_NONE
                    },
                    key: buffer[..key_len].to_vec(),
                    lang: Some(cstr(&buffer[lo..]).to_vec()),
                    lang_key: Some(cstr(&buffer[ko..]).to_vec()),
                    text: Some(buffer[pl..pl + uncompressed_length].to_vec()),
                    text_length: 0,
                    itxt_length: uncompressed_length,
                };
                if self.set_text_2(info, &[text])? == 0 {
                    return Ok(HandleResult::Ok);
                }
                errmsg = Some("out of memory".to_string());
            }
        } else {
            errmsg = Some("bad compression info".to_string());
        }
        if let Some(m) = errmsg {
            self.chunk_benign_error(m)?;
        }
        Ok(HandleResult::Error)
    }

    /// `png_cache_unknown_chunk`: utility function for png_handle_unknown; set up `unknown_chunk`.
    /// Returns false (after a benign error) when the chunk exceeds the memory limits.
    // C: pngrutil.c:png_cache_unknown_chunk
    fn cache_unknown_chunk(&mut self, length: u32) -> Result<bool> {
        let limit = self.chunk_max();
        self.unknown_chunk.data = Vec::new();
        let mut have_data = false;
        if length as usize <= limit {
            let name = self.chunk_name.to_be_bytes();
            self.unknown_chunk.name = [name[0], name[1], name[2], name[3], 0];
            // 'mode' is a flag array, only the bottom four bits matter here
            self.unknown_chunk.location = self.mode as u8;
            if length == 0 {
                self.unknown_chunk.data = Vec::new();
            } else {
                // Do a 'warn' here - it is handled below.
                if let Some(d) = self.malloc_warn_zeroed(length as usize) {
                    self.unknown_chunk.data = d;
                    have_data = true;
                }
            }
        }
        if !have_data && length > 0 {
            // This is benign because we clean up correctly
            self.crc_finish(length)?;
            self.chunk_benign_error("unknown chunk exceeds memory limits")?;
            return Ok(false);
        }
        if length > 0 {
            let mut data = std::mem::take(&mut self.unknown_chunk.data);
            let r = self.crc_read(&mut data);
            self.unknown_chunk.data = data;
            r?;
        }
        self.crc_finish(0)?;
        Ok(true)
    }

    /// `png_handle_unknown`: unknown (or known-but-disabled) chunk handling; `keep` is the
    /// `png_chunk_unknown_handling` value. Runs the user callback, saves into `info.unknown_chunks`, errors on
    /// unhandled critical chunks.
    // C: pngrutil.c:png_handle_unknown
    pub fn handle_unknown(
        &mut self,
        info: &mut Info,
        length: u32,
        keep: i32,
    ) -> Result<HandleResult> {
        let mut keep = keep;
        let mut handled = HandleResult::Discarded; // the default

        // The user callback takes precedence over the chunk keep value, but the keep value is still required to
        // validate a save of a critical chunk.
        if self.read_user_chunk_fn.is_some() {
            if self.cache_unknown_chunk(length)? {
                // Callback to user unknown chunk handler
                let mut f = self.read_user_chunk_fn.take();
                let mut chunk = std::mem::take(&mut self.unknown_chunk);
                let r = match f.as_mut() {
                    Some(cb) => cb(self, &mut chunk),
                    None => Ok(0),
                };
                self.unknown_chunk = chunk;
                // The callback may itself have installed a new callback; otherwise put ours back.
                if self.read_user_chunk_fn.is_none() {
                    self.read_user_chunk_fn = f;
                }
                let ret = r?;
                // ret is: negative: An error occurred; png_chunk_error will be called. zero: The chunk was not
                // handled, the chunk will be discarded unless png_set_keep_unknown_chunks has been used to set a
                // 'keep' behavior for this particular chunk, in which case that will be used. A critical chunk
                // will cause an error at this point unless it is to be saved. positive: The chunk was handled,
                // libpng will ignore/discard it.
                if ret < 0 {
                    return Err(self.chunk_error("error in user chunk"));
                } else if ret == 0 {
                    // If the keep value is 'default' or 'never' override it, but still error out on critical
                    // chunks unless the keep value is 'always'. While this is weird it is the behavior in 1.4.12.
                    if keep < PNG_HANDLE_CHUNK_IF_SAFE {
                        // PNG_SET_UNKNOWN_CHUNKS_SUPPORTED
                        if self.unknown_default < PNG_HANDLE_CHUNK_IF_SAFE {
                            self.chunk_warning("Saving unknown chunk:");
                            self.app_warning(
                                "forcing save of an unhandled chunk; please call png_set_keep_unknown_chunks",
                            )?;
                            // with keep = PNG_HANDLE_CHUNK_IF_SAFE
                        }
                        keep = PNG_HANDLE_CHUNK_IF_SAFE;
                    }
                } else {
                    // chunk was handled
                    handled = HandleResult::Ok;
                    // Critical chunks can be safely discarded at this point.
                    keep = PNG_HANDLE_CHUNK_NEVER;
                }
            } else {
                keep = PNG_HANDLE_CHUNK_NEVER; // insufficient memory
            }
        } else {
            // Use the SAVE_UNKNOWN_CHUNKS code or skip the chunk.
            // keep is currently just the per-chunk setting, if there was no setting change it to the global
            // default now (not that this may still be AS_DEFAULT) then obtain the cache of the chunk if
            // required, if not simply skip the chunk.
            if keep == PNG_HANDLE_CHUNK_AS_DEFAULT {
                keep = self.unknown_default;
            }
            if keep == PNG_HANDLE_CHUNK_ALWAYS
                || (keep == PNG_HANDLE_CHUNK_IF_SAFE && chunk_ancillary(self.chunk_name))
            {
                if !self.cache_unknown_chunk(length)? {
                    keep = PNG_HANDLE_CHUNK_NEVER;
                }
            } else {
                self.crc_finish(length)?;
            }
        }

        // PNG_STORE_UNKNOWN_CHUNKS_SUPPORTED: now store the chunk in the chunk list if appropriate, and if the
        // limits permit it.
        if keep == PNG_HANDLE_CHUNK_ALWAYS
            || (keep == PNG_HANDLE_CHUNK_IF_SAFE && chunk_ancillary(self.chunk_name))
        {
            let mut store = true;
            match self.user_chunk_cache_max {
                2 => {
                    self.user_chunk_cache_max = 1;
                    self.chunk_benign_error("no space in chunk cache")?;
                    // FALLTHROUGH
                    // NOTE: prior to 1.6.0 case 1 resulted in an unknown critical chunk being skipped, now there
                    // will be a hard error below.
                    store = false;
                }
                1 => store = false,
                0 => {} // no limit
                _ => {
                    // not at limit
                    self.user_chunk_cache_max -= 1;
                }
            }
            if store {
                // Here when the limit isn't reached or when limits are compiled out; store the chunk.
                let chunk = self.unknown_chunk.clone();
                self.set_unknown_chunks(info, &[chunk])?;
                handled = HandleResult::Saved;
            }
        }

        // Regardless of the error handling below the cached data (if any) can be freed now.
        self.unknown_chunk.data = Vec::new();

        // Check for unhandled critical chunks
        if handled < HandleResult::Saved && !chunk_ancillary(self.chunk_name) {
            return Err(self.chunk_error("unhandled critical chunk"));
        }
        Ok(handled)
    }
}
