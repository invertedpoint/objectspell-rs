//! How the macros treat what you write.
//!
//! The emitters are declared in a nested module on purpose: a sender that came out private would
//! still be callable from the module that declared it, so the mistake only shows from outside.

mod elsewhere {
    #[objectspell::emitter]
    pub trait Quiet {
        /// Declared with no visibility, the way a real trait method is.
        async fn plain();
    }

    #[objectspell::state]
    pub struct Quiet {}

    #[objectspell::emitter]
    pub trait Loud {
        /// Declared `pub`, which stays supported.
        async fn explicit();
    }

    #[objectspell::state]
    pub struct Loud {}
}

#[tokio::test]
async fn a_signal_declared_without_pub_is_reachable() {
    elsewhere::Quiet::default().plain().await;
}

#[tokio::test]
async fn a_signal_declared_with_pub_is_reachable() {
    elsewhere::Loud::default().explicit().await;
}

/// A component with a field of its own.
#[objectspell::state]
pub struct Jar {
    lid: bool,
}

/// A component with none, not even braces.
#[objectspell::state]
pub struct Pebble;

/// The queue is made in `into_state()`. A second one in the component would do nothing but cost time,
/// above all when a topology stops.
#[test]
fn only_an_emitter_is_added_to_a_component() {
    // No `..` in either pattern, so any other added field fails to compile.
    let Jar {
        lid,
        emitter_core: _,
    } = Jar::init(true);
    assert!(lid);
    let Pebble { emitter_core: _ } = Pebble::init();
}
