//! ripgrep's file types (`-t rust`): whether a name is one.

/// Why ripgrep's type table rejected a `fileType` name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTypeSelectError(String);

impl std::fmt::Display for FileTypeSelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FileTypeSelectError {}

impl From<FileTypeSelectError> for String {
    fn from(error: FileTypeSelectError) -> Self {
        error.0
    }
}

/// Selects `name` from ripgrep's default type table as a walk does: the
/// table's own refusal when it names no type.
pub fn select_file_type(name: &str) -> Result<(), FileTypeSelectError> {
    let mut table = ignore::types::TypesBuilder::new();
    table.add_defaults();
    table.select(name);
    table
        .build()
        .map(drop)
        .map_err(|error| FileTypeSelectError(error.to_string()))
}

#[cfg(test)]
mod tests;
