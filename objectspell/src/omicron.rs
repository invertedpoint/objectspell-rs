//! The core that objectspell's own internals are built on, and that other libraries can build on
//! too. It is two traits: [`On`] and [`Trigger`].
//!
//! A *point* is one part of a library with one job. A *moment* is a note that points pass each
//! other, such as "somebody passed". A *scheme* lists, for each moment, the points that react to
//! it, in order. Wiring lives in the scheme alone: a point never names another point.
//!
//! # A turnstile
//!
//! A counter and a log. Each `Passed` goes to the log, then to the counter. When the room is full,
//! the counter triggers `Full`, and the log writes that down too.
//!
//! ```
//! use std::cell::{Cell, RefCell};
//!
//! use objectspell::omicron::{On, Trigger};
//!
//! // Moments. `Passed` borrows, so its lifetime is written out wherever its type is named.
//! struct Passed<'a> {
//!     who: &'a str,
//! }
//! struct Full;
//!
//! // Points.
//! struct Counter {
//!     room: u32,
//!     inside: Cell<u32>,
//! }
//! struct Log(RefCell<Vec<String>>);
//!
//! // The first line of an impl says which moment a point reacts to, and which moments it may
//! // trigger. It names no scheme.
//! impl<S: Trigger<Full>> On<Passed<'_>, S> for Counter {
//!     fn on(&self, _moment: &Passed<'_>, scheme: &S) {
//!         self.inside.set(self.inside.get() + 1);
//!         if self.inside.get() == self.room {
//!             scheme.trigger(Full);
//!         }
//!     }
//! }
//! impl<S> On<Passed<'_>, S> for Log {
//!     fn on(&self, moment: &Passed<'_>, _scheme: &S) {
//!         self.0.borrow_mut().push(format!("{} passed", moment.who));
//!     }
//! }
//! impl<S> On<Full, S> for Log {
//!     fn on(&self, _moment: &Full, _scheme: &S) {
//!         self.0.borrow_mut().push("full".to_string());
//!     }
//! }
//!
//! // The scheme: one `Trigger` impl per moment. Each is that moment's list.
//! struct Turnstile {
//!     counter: Counter,
//!     log: Log,
//! }
//! impl Trigger<Passed<'_>> for Turnstile {
//!     fn trigger(&self, moment: Passed<'_>) {
//!         self.log.on(&moment, self);
//!         self.counter.on(&moment, self);
//!     }
//! }
//! impl Trigger<Full> for Turnstile {
//!     fn trigger(&self, moment: Full) {
//!         self.log.on(&moment, self);
//!     }
//! }
//!
//! let turnstile = Turnstile {
//!     counter: Counter { room: 2, inside: Cell::new(0) },
//!     log: Log(RefCell::new(Vec::new())),
//! };
//! turnstile.trigger(Passed { who: "Ann" });
//! turnstile.trigger(Passed { who: "Bob" });
//! assert_eq!(*turnstile.log.0.borrow(), ["Ann passed", "Bob passed", "full"]);
//! ```
//!
//! # Rules
//!
//! 1. **One direction.** A reaction returns nothing. To answer, a point triggers a moment back.
//! 2. **Synchronous and depth-first.** A moment triggered inside a reaction is handled completely
//!    before the next point in the outer list runs.
//! 3. **The scheme is the only wiring.** The order of a list is the order of the reactions, and
//!    any order your library depends on, such as the steps of a shutdown, is written there.
//! 4. **No reading across points.** A point keeps its own copy of what it needs, learned from
//!    moments. Then each point can be tested by feeding it moments.
//! 5. **No lock that a reaction may take is held while triggering.** A nested reaction may need
//!    it. Other locks may be held.
//! 6. **A point changes its own state before it triggers.** A nested reaction then finds the
//!    change already made. A change that may happen only once is a single compare-and-swap,
//!    because moments can come from many threads.
//! 7. **Reactions that can run while a thread unwinds must not panic.** A reaction can run
//!    inside a destructor, and a destructor can run while the thread unwinds from an earlier
//!    panic. A panic that leaves a destructor during unwinding aborts the process, but one that is
//!    caught inside the destructor does not. So such reactions take their locks with
//!    `unwrap_or_else(PoisonError::into_inner)`, never `unwrap()`: the earlier panic may have
//!    poisoned them. Not every build unwinds: with `panic = "abort"`, the default on some targets,
//!    such as `wasm32-unknown-unknown` and `wasm32-wasip1`, and a profile setting on the rest, the
//!    first panic aborts.
//! 8. **Loops must end.** A moment that leads back to itself recurses until something stops it,
//!    and a loop that nothing stops overflows the stack, or hangs in an optimised build. The point
//!    that ends a loop records its state before it triggers (rule 6), so the moment that comes back
//!    finds nothing to do. A point that triggered first and recorded after would never get to
//!    recording.
//! 9. **What outlives a reaction keeps a narrow handle.** `on` only lends the scheme, and a point
//!    never keeps it. Whatever triggers after a reaction has returned, such as a task, keeps a
//!    handle of the library's own that can trigger only the moments its holder causes.
//!
//! # Three details of Rust
//!
//! **A borrowed moment takes `'_` in an impl, and `for<'a>` in a bound.** In an impl header, write
//! `On<Passed<'_>, S>`, and `&Passed<'_>` in the method below it. Leaving it out of the header is
//! an error (E0726). Leaving it out of the method compiles without a warning by default, but write
//! it anyway: it shows that the moment borrows. (The `rust_2018_idioms` lints warn about it.) In a
//! bound, `'_` is not allowed (E0637). A lifetime on the impl fails as soon as the borrow is
//! shorter than that lifetime: with E0597 for a local variable, and with an error that has no code
//! ("lifetime may not live long enough") for a borrow of the moment the reaction was lent. The
//! form that works reads "for any borrow, however short":
//! write the bound as `S: for<'a> Trigger<Passed<'a>>`.
//!
//! **`S` stays `Sized`.** A point is tested with a small recording scheme, which can record several
//! moments, where a `dyn Trigger<M>` names only one. If `dyn` schemes are wanted later, `On` would
//! have to change first, in objectspell: adding `?Sized` to its `S` loosens a bound and breaks no
//! impl. Only then could a point add `S: ?Sized` to its own impl. Doing only that half today fails
//! with E0277 on `S`, and passing a `dyn Trigger<M>` to a point without it fails with E0277 too, on
//! `dyn Trigger<M>`.
//!
//! **A scheme is a concrete type.** A scheme that names its points by type has `Trigger` impls
//! that hold without conditions. A scheme that is generic over its points sends the compiler in
//! circles when its lists loop (E0275). So a test scheme that loops also names its points by type.
//!
//! # What the first line doesn't name does not compile
//!
//! A point's first line lists the moments it may trigger. Triggering any other moment is an
//! error. If the first line names no moment, `trigger` isn't found for `&S` (E0599), as below. If
//! it names one, the types don't match (E0308). If it names several, `S` doesn't implement
//! `Trigger` for that moment (E0277).
//!
//! ```compile_fail
//! use objectspell::omicron::{On, Trigger};
//!
//! struct Passed;
//! struct Full;
//! struct Counter;
//!
//! impl<S> On<Passed, S> for Counter {
//!     fn on(&self, _moment: &Passed, scheme: &S) {
//!         scheme.trigger(Full);
//!     }
//! }
//! ```
//!
//! The same block, with the moment named on the first line, compiles. It is here because rustdoc
//! does not check which error a `compile_fail` block gives: without its twin, the block above
//! would pass on any error, a typo included.
//!
//! ```
//! use objectspell::omicron::{On, Trigger};
//!
//! struct Passed;
//! struct Full;
//! struct Counter;
//!
//! impl<S: Trigger<Full>> On<Passed, S> for Counter {
//!     fn on(&self, _moment: &Passed, scheme: &S) {
//!         scheme.trigger(Full);
//!     }
//! }
//! ```

/// A point's reaction to moment `M`. It may trigger more moments on `scheme`.
pub trait On<M, S> {
    /// React to `moment`. The scheme is only lent: a point never keeps it.
    fn on(&self, moment: &M, scheme: &S);
}

/// A scheme: it hands moment `M` to the points listed for it, in order.
pub trait Trigger<M> {
    /// Run every reaction to `moment`, and all that those reactions trigger, before returning.
    fn trigger(&self, moment: M);
}

#[cfg(test)]
mod tests {
    use super::{On, Trigger};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<String>>>;

    struct Plain;
    struct Outer;
    struct Inner;

    struct First(Log);
    struct Second(Log);

    impl<S> On<Plain, S> for First {
        fn on(&self, _: &Plain, _: &S) {
            self.0.borrow_mut().push("first: plain".into());
        }
    }
    impl<S: Trigger<Inner>> On<Outer, S> for First {
        fn on(&self, _: &Outer, scheme: &S) {
            self.0.borrow_mut().push("first: outer".into());
            scheme.trigger(Inner);
            self.0.borrow_mut().push("first: outer done".into());
        }
    }
    impl<S> On<Plain, S> for Second {
        fn on(&self, _: &Plain, _: &S) {
            self.0.borrow_mut().push("second: plain".into());
        }
    }
    impl<S> On<Outer, S> for Second {
        fn on(&self, _: &Outer, _: &S) {
            self.0.borrow_mut().push("second: outer".into());
        }
    }
    impl<S> On<Inner, S> for Second {
        fn on(&self, _: &Inner, _: &S) {
            self.0.borrow_mut().push("second: inner".into());
        }
    }

    struct Tiny {
        first: First,
        second: Second,
    }

    impl Trigger<Plain> for Tiny {
        fn trigger(&self, moment: Plain) {
            self.first.on(&moment, self);
            self.second.on(&moment, self);
        }
    }
    impl Trigger<Outer> for Tiny {
        fn trigger(&self, moment: Outer) {
            self.first.on(&moment, self);
            self.second.on(&moment, self);
        }
    }
    impl Trigger<Inner> for Tiny {
        fn trigger(&self, moment: Inner) {
            self.second.on(&moment, self);
        }
    }

    fn tiny() -> (Tiny, Log) {
        let log = Log::default();
        let scheme = Tiny {
            first: First(log.clone()),
            second: Second(log.clone()),
        };
        (scheme, log)
    }

    #[test]
    fn a_list_runs_in_its_order() {
        let (scheme, log) = tiny();
        scheme.trigger(Plain);
        assert_eq!(*log.borrow(), ["first: plain", "second: plain"]);
    }

    #[test]
    fn a_moment_triggered_inside_a_reaction_finishes_before_the_next_point_runs() {
        let (scheme, log) = tiny();
        scheme.trigger(Outer);
        assert_eq!(
            *log.borrow(),
            [
                "first: outer",
                "second: inner",
                "first: outer done",
                "second: outer"
            ]
        );
    }

    #[test]
    fn a_point_is_tested_alone_on_a_scheme_that_only_records() {
        #[derive(Default)]
        struct Recording(RefCell<u32>);
        impl Trigger<Inner> for Recording {
            fn trigger(&self, _: Inner) {
                *self.0.borrow_mut() += 1;
            }
        }

        let first = First(Log::default());
        let recording = Recording::default();
        first.on(&Outer, &recording);
        assert_eq!(*recording.0.borrow(), 1);
    }
}
