//! Headless driver for the gregbook decoder libraries (readpng, readppm, readpng2); the X11/Win32 windows of
//! rpng-x, rpng2-x, rpng-win, rpng2-win are not ported.
#![forbid(unsafe_code)]

fn main() {
    png_tools::gregbook::headless::run()
}
