//! The TexInk compile worker. It dials out to the server with a worker key,
//! receives jobs with presigned URLs, builds each project with `latexmk` in
//! a sandbox and uploads the results. It holds no database access, no
//! storage keys and no user tokens.

pub mod build;
pub mod sandbox;
pub mod worker;
pub mod workspace;
