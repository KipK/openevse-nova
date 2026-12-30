//! The JSON of the API: one reader for every request body ([`read()`]) and one writer for every
//! document ([`to_slice`]). A type adds its list of fields and no parser or formatter of its own:
//! that is what keeps the image small. `#[inline(never)]` marks the steps that the compiler would
//! otherwise copy into the code of every type (6 KB).

mod read;
mod write;

pub(crate) use read::{body, read, Field, Milli, Present, Read, Reader};
pub(crate) use write::to_slice;
