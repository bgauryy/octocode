/// `value` for the rest of the test process: a fixture whose type asks for
/// `'static` and whose content a test computes. Test code leaks here only, so
/// the ban on leaks in `clippy.toml` holds everywhere else.
#[expect(
    clippy::disallowed_methods,
    reason = "a test process is short and its fixtures are few: no server outlives them"
)]
pub fn kept<T: ?Sized>(value: impl Into<Box<T>>) -> &'static T {
    Box::leak(value.into())
}
