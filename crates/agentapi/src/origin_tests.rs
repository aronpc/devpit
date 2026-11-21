use super::*;

/// The environment is the process's own: a test that touches the origin
/// variable holds this, so none reads another's half-set.
static ORIGIN_HELD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The environment a routine's turn sets names the routine's origin under
/// the variable everything inherits.
#[test]
fn the_routines_origin_is_read_off_the_environment() {
    let _held = ORIGIN_HELD.lock().expect("the environment is one");
    std::env::set_var(ORIGIN_ENV, ROUTINE);
    assert_eq!(of_turn(), Some(ROUTINE));
    std::env::remove_var(ORIGIN_ENV);
}

/// A value devpit does not say is not an origin, and neither is nothing:
/// a regular session's processes carry none.
#[test]
fn nothing_else_passes_for_an_origin() {
    let _held = ORIGIN_HELD.lock().expect("the environment is one");
    std::env::set_var(ORIGIN_ENV, "the person, honest");
    assert_eq!(of_turn(), None, "not a value devpit says");
    std::env::remove_var(ORIGIN_ENV);
    assert_eq!(of_turn(), None, "and no variable is no origin");
}
