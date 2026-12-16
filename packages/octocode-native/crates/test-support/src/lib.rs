//! Fixtures for the workspace's tests, in a crate only dev-dependencies name,
//! so no release graph carries them: the wiremock mounts and responders
//! (`mock_http`), the fixture TOML grammar (`conformance`), JSON values
//! written as JSON text and parsed at run time (`json_fixture`), and computed
//! values kept for the test process (`kept`).
pub mod conformance;
pub mod cpu;
mod json;
mod kept;
pub mod mock_http;
mod tmp_dir;

pub use json::{commit_field, json_fixture};
pub use kept::kept;
pub use tmp_dir::TmpDir;
