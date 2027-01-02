mod archetype_depth_w55;
mod archetype_depth_w57;
mod archetype_depth_w61;
mod archetype_w75;
mod bdd;
mod deep;
mod deep_w42;
mod deep_w68;
mod identity_security;
mod properties;
mod unit;

/// A lower-case letter followed by up to max_tail letters, digits or underscores.
fn path_segment(max_tail: usize) -> impl proptest::strategy::Strategy<Value = String> {
    use proptest::prelude::*;

    let tail = prop::sample::select(
        ('a'..='z')
            .chain('0'..='9')
            .chain(['_'])
            .collect::<Vec<_>>(),
    );
    (
        prop::char::range('a', 'z'),
        prop::collection::vec(tail, 0..=max_tail),
    )
        .prop_map(|(first, rest)| std::iter::once(first).chain(rest).collect())
}
