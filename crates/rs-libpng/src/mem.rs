//! pngmem.c: allocation helpers and limits. Memory is `Vec`-based; `Png::alloc_limit` models a failing allocator
//! (`png_malloc_base` returns NULL for requests above it, or when the system allocator itself refuses).
//! The C user-memory callbacks (`png_set_mem_fn`) are not modelled beyond keeping `mem_ptr` (the C-ABI crate owns
//! them). Also holds the thin `br_*` bridge to helpers owned by png.rs, so a rename there is a one-place fix.
// C: pngmem.c

use crate::types::*;

/// `sizeof(png_text)` on LP64: used for the array-size arithmetic of `png_realloc_array` (alloc-limit modelling).
pub const SIZEOF_PNG_TEXT: usize = 56;
/// `sizeof(png_sPLT_t)` on LP64.
pub const SIZEOF_PNG_SPLT: usize = 32;
/// `sizeof(png_unknown_chunk)` on LP64.
pub const SIZEOF_PNG_UNKNOWN_CHUNK: usize = 32;

impl Png {
    /// `png_calloc`: zero-filled; `Err("Out of memory")` on failure.
    // C: pngmem.c:png_calloc
    pub fn calloc(&mut self, size: usize) -> Result<Vec<u8>> {
        // png_malloc() already returns zeroed memory here, so the memset is implicit.
        self.malloc(size)
    }

    /// `png_malloc_base`: `None` when the allocation cannot be done (above `alloc_limit`, or the system refuses).
    /// Returned memory is zero-filled.
    // C: pngmem.c:png_malloc_base
    pub fn malloc_base(&self, size: usize) -> Option<Vec<u8>> {
        if size > self.alloc_limit {
            return None;
        }
        let mut v: Vec<u8> = Vec::new();
        if v.try_reserve_exact(size).is_err() {
            return None;
        }
        v.resize(size, 0);
        Some(v)
    }

    /// `png_malloc_array_checked`: only the failure decision (no buffer is allocated).
    // C: pngmem.c:png_malloc_array_checked
    fn malloc_array_checked_ok(&self, nelements: i32, element_size: usize) -> bool {
        let req = nelements as usize; // known to be > 0
        if req <= usize::MAX / element_size {
            return req * element_size <= self.alloc_limit;
        }
        false
    }

    /// `png_malloc_array`: `Ok(None)` is the NULL return.
    // C: pngmem.c:png_malloc_array
    pub fn malloc_array(&mut self, nelements: i32, element_size: usize) -> Result<Option<Vec<u8>>> {
        if nelements <= 0 || element_size == 0 {
            return Err(self.error("internal error: array alloc"));
        }
        let req = nelements as usize;
        if req <= usize::MAX / element_size {
            return Ok(self.malloc_base(req * element_size));
        }
        Ok(None)
    }

    /// Failure decision of `png_malloc_array` without allocating the buffer: `Ok(true)` when the allocation would
    /// succeed. Used where the Rust code keeps its own typed storage.
    // C: pngmem.c:png_malloc_array
    pub fn malloc_array_check(&mut self, nelements: i32, element_size: usize) -> Result<bool> {
        if nelements <= 0 || element_size == 0 {
            return Err(self.error("internal error: array alloc"));
        }
        Ok(self.malloc_array_checked_ok(nelements, element_size))
    }

    /// `png_realloc_array`: new zero-filled array of `old_elements + add_elements` elements with the old contents
    /// copied in; `Ok(None)` is the NULL return (too large / out of memory).
    // C: pngmem.c:png_realloc_array
    pub fn realloc_array(
        &mut self,
        old_array: Option<&[u8]>,
        old_elements: i32,
        add_elements: i32,
        element_size: usize,
    ) -> Result<Option<Vec<u8>>> {
        if add_elements <= 0
            || element_size == 0
            || old_elements < 0
            || (old_array.is_none() && old_elements > 0)
        {
            return Err(self.error("internal error: array realloc"));
        }
        if add_elements <= i32::MAX - old_elements {
            let total = old_elements + add_elements;
            let req = total as usize;
            if req <= usize::MAX / element_size {
                if let Some(mut new_array) = self.malloc_base(req * element_size) {
                    if old_elements > 0 {
                        if let Some(old) = old_array {
                            let n = (element_size * old_elements as usize).min(old.len());
                            new_array[..n].copy_from_slice(&old[..n]);
                        }
                    }
                    return Ok(Some(new_array));
                }
            }
        }
        Ok(None)
    }

    /// Failure decision of `png_realloc_array` (same errors and limits) without building the array. `has_old` is
    /// `old_array != NULL`. `Ok(true)` when the C would return a non-NULL pointer.
    // C: pngmem.c:png_realloc_array
    pub fn realloc_array_check(
        &mut self,
        has_old: bool,
        old_elements: i32,
        add_elements: i32,
        element_size: usize,
    ) -> Result<bool> {
        if add_elements <= 0
            || element_size == 0
            || old_elements < 0
            || (!has_old && old_elements > 0)
        {
            return Err(self.error("internal error: array realloc"));
        }
        if add_elements <= i32::MAX - old_elements {
            return Ok(self.malloc_array_checked_ok(old_elements + add_elements, element_size));
        }
        Ok(false)
    }

    /// `png_malloc`: raises "Out of memory" when the allocation fails.
    // C: pngmem.c:png_malloc
    pub fn malloc(&mut self, size: usize) -> Result<Vec<u8>> {
        match self.malloc_base(size) {
            Some(v) => Ok(v),
            None => Err(self.error("Out of memory")), // 'm' means png_malloc
        }
    }

    /// `png_malloc_default` (bypasses the user allocator; here identical to `malloc` but the message differs).
    // C: pngmem.c:png_malloc_default
    pub fn malloc_default(&mut self, size: usize) -> Result<Vec<u8>> {
        match self.malloc_base(size) {
            Some(v) => Ok(v),
            None => Err(self.error("Out of Memory")), // 'M' means png_malloc_default
        }
    }

    /// `png_malloc_warn`: issues the warning "Out of memory" and returns `None` instead of raising an error.
    // C: pngmem.c:png_malloc_warn
    pub fn malloc_warn(&mut self, size: usize) -> Option<Vec<u8>> {
        match self.malloc_base(size) {
            Some(v) => Some(v),
            None => {
                self.warning("Out of memory");
                None
            }
        }
    }

    /// `png_free`: memory is released by dropping; kept so ported call sites stay one-to-one.
    // C: pngmem.c:png_free
    pub fn free<T>(&self, ptr: T) {
        drop(ptr);
    }

    /// `png_free_default`
    // C: pngmem.c:png_free_default
    pub fn free_default<T>(&self, ptr: T) {
        drop(ptr);
    }

    /// `png_set_mem_fn`: stores the opaque `mem_ptr` token (the C-ABI crate keeps the malloc/free callbacks).
    // C: pngmem.c:png_set_mem_fn
    pub fn set_mem_fn(&mut self, mem_ptr: usize) {
        self.mem_ptr = mem_ptr;
    }

    // C: pngmem.c:png_get_mem_ptr
    pub fn get_mem_ptr(&self) -> usize {
        self.mem_ptr
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Bridge to png.rs (owner: worker "png"). Everything get.rs / set.rs needs from there goes through these names.
// ---------------------------------------------------------------------------------------------------------------

/// `png_muldiv`: `a * times / divisor` rounded, `None` on overflow / zero divisor.
// C: png.c:png_muldiv
pub(crate) fn muldiv(a: i32, times: i32, divisor: i32) -> Option<i32> {
    crate::png::muldiv(a, times, divisor)
}

/// `png_XYZ_from_xy`: `Some` when the C returns 0.
// C: png.c:png_XYZ_from_xy
pub(crate) fn xyz_from_xy(xy: &Xy) -> Option<Xyz> {
    let mut xyz = Xyz::default();
    if crate::png::xyz_from_xy(&mut xyz, xy) == 0 {
        Some(xyz)
    } else {
        None
    }
}

/// `png_xy_from_XYZ`: `Some` when the C returns 0.
// C: png.c:png_xy_from_XYZ
pub(crate) fn xy_from_xyz(xyz: &Xyz) -> Option<Xy> {
    let mut xy = Xy::default();
    if crate::png::xy_from_xyz(&mut xy, xyz) == 0 {
        Some(xy)
    } else {
        None
    }
}

/// `png_check_fp_string` (the string is cut at its first NUL, like `strlen`).
// C: png.c:png_check_fp_string
pub(crate) fn check_fp_string(string: &[u8]) -> bool {
    let n = string.iter().position(|&b| b == 0).unwrap_or(string.len());
    crate::png::check_fp_string(string, n) != 0
}

impl Png {
    /// `png_fixed(png_ptr, fp, text)`
    // C: png.c:png_fixed
    pub(crate) fn br_fixed(&mut self, fp: f64, text: &str) -> Result<i32> {
        self.fixed(fp, text)
    }

    /// `png_fixed_ITU(png_ptr, fp, text)`
    // C: png.c:png_fixed_ITU
    pub(crate) fn br_fixed_itu(&mut self, fp: f64, text: &str) -> Result<u32> {
        self.fixed_itu(fp, text)
    }

    /// `png_ascii_from_fp(png_ptr, ascii, size, fp, precision)`: the produced string (without the NUL).
    // C: png.c:png_ascii_from_fp
    pub(crate) fn br_ascii_from_fp(
        &mut self,
        size: usize,
        fp: f64,
        precision: i32,
    ) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; size];
        self.ascii_from_fp(&mut buf, size, fp, precision as u32)?;
        let n = buf.iter().position(|&b| b == 0).unwrap_or(size);
        buf.truncate(n);
        Ok(buf)
    }

    /// `png_ascii_from_fixed(png_ptr, ascii, size, fp)`: the produced string (without the NUL).
    // C: png.c:png_ascii_from_fixed
    pub(crate) fn br_ascii_from_fixed(&mut self, size: usize, fp: i32) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; size];
        self.ascii_from_fixed(&mut buf, size, fp)?;
        let n = buf.iter().position(|&b| b == 0).unwrap_or(size);
        buf.truncate(n);
        Ok(buf)
    }

    /// `png_free_data(png_ptr, info_ptr, mask, num)`
    // C: png.c:png_free_data
    pub(crate) fn br_free_data(&mut self, info: &mut Info, mask: u32, num: i32) {
        self.free_data(info, mask, num)
    }

    /// `png_check_IHDR(...)`
    // C: png.c:png_check_IHDR
    pub(crate) fn br_check_ihdr(
        &mut self,
        width: u32,
        height: u32,
        bit_depth: i32,
        color_type: i32,
        interlace_type: i32,
        compression_type: i32,
        filter_type: i32,
    ) -> Result<()> {
        self.check_ihdr(
            width,
            height,
            bit_depth,
            color_type,
            interlace_type,
            compression_type,
            filter_type,
        )
    }
}
