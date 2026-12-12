//! Types shared across crates: ids, roles and the API error shape with its
//! stable error codes.

pub mod error;
pub mod id;
pub mod role;
pub mod worker;

pub use error::{ApiError, ErrorBody, ErrorCode};
pub use id::new_id;
pub use role::ProjectRole;
