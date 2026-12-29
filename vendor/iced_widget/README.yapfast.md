# Yapfast's iced_widget

This is iced_widget 0.14.2 from crates.io under its original MIT licence (as
the crate's manifest declares; the published crate ships no licence file). The
root `Cargo.toml` patches it in through `[patch.crates-io]`.

One change, marked `Yapfast port` in `src/button.rs`: a button eases between
its looks (rest, hover, press) and sinks a little under a press, where stock
it changes at once. It asks for redraws only while it moves, and changes at
once until the app calls `button::set_animated(true)`, as with Reduce motion.
