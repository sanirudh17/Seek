//! Reading and tidying names for batch rename. The clean-up, the letter
//! cases, the dates and the places come from Sorta (MIT, licenses/sorta.txt);
//! what a photo or a song says about itself is read here.
pub mod case;
pub mod clean;
mod dates;
pub mod details;
pub mod places;
