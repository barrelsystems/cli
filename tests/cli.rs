/// Exercises argument parsing, dispatch, output and exit codes through the real CLI binary.
#[test]
fn cli_behavior() {
    trycmd::TestCases::new().case("tests/cmd/*.trycmd");
}
