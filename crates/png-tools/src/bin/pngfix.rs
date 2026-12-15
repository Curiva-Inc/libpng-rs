//! Port of `contrib/tools/pngfix.c` (see `png_tools::pngfix`).
// C: contrib/tools/pngfix.c

use png_tools::cutil::{args_bytes, exit};

fn main() {
    let args = args_bytes();
    exit(png_tools::pngfix::main_with_args(&args));
}
