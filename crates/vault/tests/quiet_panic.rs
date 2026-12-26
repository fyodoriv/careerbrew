//! A panic that the YAML reader catches prints nothing (#2381). This test
//! has its own program, so no other test installs the panic hook first.
use careerbrew_vault::pyyaml_read::quietly;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn a_caught_panic_prints_nothing() {
    static PRINTED: AtomicUsize = AtomicUsize::new(0);
    // This hook stands where the default one prints.
    std::panic::set_hook(Box::new(|_| {
        PRINTED.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(quietly(|| panic!("made up")), None::<()>);
    assert_eq!(PRINTED.load(Ordering::SeqCst), 0);
}
